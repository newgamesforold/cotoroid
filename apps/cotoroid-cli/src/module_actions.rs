// SPDX-License-Identifier: GPL-3.0-or-later

//! `module run ... --use-item --security --bash --cast --lock --action-trace`
//! (ADR-0030, `specs/items.md` section 10, `specs/interaction.md` section 8).
//!
//! * `--use-item TICK:#ACTOR:#ITEM[:#TARGET]` schedules `UseItem` for the
//!   actor (the leader) at the tick; ITEM is `#N` / `N` (an item id) or a
//!   tag (found as for `--equip`); TARGET is `#N` or a tag, by default the
//!   actor.
//! * `--security TICK:#OBJ[:append]` and `--bash TICK:#OBJ[:append]`
//!   schedule `Security` and `Bash` for the player.
//! * `--cast TICK:#ACTOR:POWER:#TARGET` schedules `CastPower` (POWER a row
//!   of `spells.2da`); the player's powers come from `--pc-power`.
//! * `--mode-attack TICK:#ACTOR:#TARGET:MODE` schedules `ModeAttack` (MODE a
//!   name such as `power-attack`, or `0` to `5`); `--use-skill
//!   TICK:#ACTOR:SKILL:#TARGET[:ITEM]` schedules `UseSkill` (SKILL a row of
//!   `skills.2da`).
//! * `--lock #OBJ` (**test-only**, repeatable) locks the object before the
//!   run: for content that has no locked container to bash.
//! * `--action-trace` prints one line per player-action fact.
//!
//! Output is entity ids, item ids, row numbers and counts; never text from
//! the files.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use anyhow::{Context, bail};
use clap::Args;
use cotoroid_core::{ScheduledCommand, World};
use cotoroid_protocol::{
    AttackMode, CommandId, CommandOutcome, CoreCommand, CoreEvent, EntityId, ModuleView, QueueMode,
};

use crate::module_deferred::{Pending, is_placeholder};
use crate::module_interact::resolve_target;

/// The player-action flags of `module run`.
#[derive(Debug, Args, Clone, Default)]
pub struct ActionFlags {
    /// A `UseItem` at core tick TICK, repeatable (ADR-0030): ACTOR and
    /// TARGET are `#N` / `N` (an entity index) or a tag; ITEM is `#N` / `N`
    /// (an item id) or a tag; TARGET defaults to the actor; a trailing
    /// `:free` uses it as a free item (ADR-0047 section 2), not an action.
    /// Numbered after the `--attack` words; printed as headless Godot
    /// `--use-item` words.
    #[arg(long = "use-item", value_name = "TICK:#ACTOR:#ITEM[:#TARGET][:free]")]
    pub use_items: Vec<String>,
    /// A `UseItemAt` at core tick TICK, repeatable (ADR-0030
    /// amendment 4): a grenade thrown at a point on the floor. ACTOR is
    /// `#N` / `N` or a tag; ITEM an item id or tag; X, Y and Z are metres
    /// (Z may be left out). The core snaps the point to the walkable floor.
    #[arg(long = "throw-at", value_name = "TICK:#ACTOR:#ITEM:X:Y[:Z]")]
    pub throw_at: Vec<String>,
    /// A `Security` of the player on a locked door or container at core
    /// tick TICK, repeatable; `:append` queues behind its actions.
    #[arg(long = "security", value_name = "TICK:#OBJ[:append]")]
    pub security: Vec<String>,
    /// A `Bash` of the player on a locked door or container at core tick
    /// TICK, repeatable.
    #[arg(long = "bash", value_name = "TICK:#OBJ[:append]")]
    pub bash: Vec<String>,
    /// A `CastPower` at core tick TICK, repeatable: POWER is a row of
    /// `spells.2da` the actor knows.
    #[arg(long = "cast", value_name = "TICK:#ACTOR:POWER:#TARGET")]
    pub casts: Vec<String>,
    /// A `ModeAttack` at core tick TICK, repeatable (ADR-0022 amendment 12):
    /// ACTOR and TARGET are `#N` / `N` (an entity index) or a tag; MODE is
    /// `flurry`, `rapid-shot`, `power-attack`, `critical-strike`,
    /// `sniper-shot` or `power-blast` (or `0` to `5`, in that order).
    #[arg(long = "mode-attack", value_name = "TICK:#ACTOR:#TARGET:MODE")]
    pub mode_attacks: Vec<String>,
    /// A `UseSkill` at core tick TICK, repeatable (ADR-0042): SKILL is a row
    /// of `skills.2da`, TARGET an entity as above, ITEM (optional) an item id
    /// or tag to spend; without it the core takes the first fitting stack.
    #[arg(long = "use-skill", value_name = "TICK:#ACTOR:SKILL:#TARGET[:ITEM]")]
    pub use_skills: Vec<String>,
    /// An `AttachMine` of the leader at core tick TICK, repeatable (KotOR II,
    /// ADR-0030 amendment 27): ITEM is the id or tag of a mine in the pack.
    #[arg(long = "attach-mine", value_name = "TICK:#OBJ:ITEM")]
    pub attach_mines: Vec<String>,
    /// **Test-only.** Lock this door or container before the run, so
    /// `--security` and `--bash` have a target in content with no locked
    /// container (`#N` or a tag), repeatable.
    #[arg(long = "lock", value_name = "#OBJ")]
    pub lock: Vec<String>,
    /// **Test-only.** Put N (default 1) of the item template TEMPLATE in the
    /// player's pack before the run, for content whose save pack lacks it
    /// (the grenade families), repeatable.
    #[arg(long = "give-item", value_name = "TEMPLATE[:N]")]
    pub give: Vec<String>,
    /// Print one line per player-action fact (items used, locks tried and
    /// changed, hits on objects, objects destroyed) and the counters.
    #[arg(long)]
    pub action_trace: bool,
}

impl ActionFlags {
    /// Whether any flag asks for a player action.
    #[must_use]
    pub fn any(&self) -> bool {
        !self.use_items.is_empty()
            || !self.throw_at.is_empty()
            || !self.security.is_empty()
            || !self.bash.is_empty()
            || !self.casts.is_empty()
            || !self.mode_attacks.is_empty()
            || !self.use_skills.is_empty()
            || !self.attach_mines.is_empty()
            || !self.lock.is_empty()
            || !self.give.is_empty()
            || self.action_trace
    }

    /// Locks the `--lock` objects of the world (before the run).
    ///
    /// # Errors
    ///
    /// An unknown object, or one that cannot be locked.
    pub fn apply_locks(&self, world: &mut World, view: &ModuleView) -> anyhow::Result<()> {
        for word in &self.lock {
            let id = resolve_target(view, word)?;
            if !world.lock_object(id) {
                bail!("`{word}` is not a door or container that can be locked");
            }
            println!(
                "test lock: #{} locked before the run (open DC {}, hit points {})",
                id.index,
                world.lock_info(id).map_or(0, |l| l.open_dc),
                world.durability(id).map_or(0, |d| d.hp)
            );
        }
        Ok(())
    }

    /// Gives the `--give-item` templates to `player` (before the run).
    ///
    /// # Errors
    ///
    /// A malformed word or a template the world does not have.
    pub fn apply_gives(&self, world: &mut World, player: EntityId) -> anyhow::Result<()> {
        for word in &self.give {
            let (template, count) = match word.split_once(':') {
                Some((t, n)) => (
                    t,
                    n.trim()
                        .parse::<i32>()
                        .context("the count of --give-item")?,
                ),
                None => (word.as_str(), 1),
            };
            let item = world
                .create_item_on(template, player, count)
                .map_err(|e| anyhow::anyhow!("cannot give `{template}`: {e:?}"))?;
            println!("test item: #{} made for the player ({count} of it)", item.0);
        }
        Ok(())
    }

    /// The commands the flags schedule, for `actor` (the player).
    ///
    /// # Errors
    ///
    /// A malformed word or an unknown object, item or power.
    pub fn schedule(
        &self,
        world: &World,
        view: &ModuleView,
        player: EntityId,
        pending: &mut Pending,
    ) -> anyhow::Result<Vec<ScheduledCommand>> {
        let mut out = Vec::new();
        for t in &self.use_items {
            out.push(parse_use_item(t, world, view, pending)?);
        }
        for t in &self.throw_at {
            out.push(parse_throw_at(t, world, view, pending)?);
        }
        for t in &self.security {
            out.push(parse_lock_action(t, view, player, true, pending)?);
        }
        for t in &self.bash {
            out.push(parse_lock_action(t, view, player, false, pending)?);
        }
        for t in &self.casts {
            out.push(parse_cast(t, view, pending)?);
        }
        for t in &self.mode_attacks {
            out.push(parse_mode_attack(t, view, pending)?);
        }
        for t in &self.use_skills {
            out.push(parse_use_skill(t, world, view, pending)?);
        }
        for t in &self.attach_mines {
            out.push(parse_attach_mine(t, world, view, player, pending)?);
        }
        Ok(out)
    }
}

fn tick_of(word: &str) -> anyhow::Result<u64> {
    word.trim()
        .parse()
        .with_context(|| format!("`{word}` is not a tick number"))
}

/// Parses `TICK:#ACTOR:#ITEM[:#TARGET]`.
///
/// # Errors
///
/// A malformed word or an unknown actor, item or target.
pub fn parse_use_item(
    text: &str,
    world: &World,
    view: &ModuleView,
    pending: &mut Pending,
) -> anyhow::Result<ScheduledCommand> {
    let (body, free) = split_free(text);
    let parts: Vec<&str> = body.split(':').collect();
    if !(3..=4).contains(&parts.len()) {
        bail!("expected TICK:#ACTOR:#ITEM[:#TARGET][:free], got `{text}`");
    }
    let actor = pending.entity(view, parts[1])?;
    let owners: &[EntityId] = if is_placeholder(actor) { &[] } else { &[actor] };
    let item = crate::module_inventory::resolve_item(world, parts[2], owners, pending)?;
    let target = match parts.get(3) {
        Some(t) if !t.trim().is_empty() => pending.entity(view, t)?,
        _ => actor,
    };
    Ok(ScheduledCommand {
        tick: tick_of(parts[0])?,
        id: CommandId(0),
        command: CoreCommand::UseItem {
            actor,
            item,
            target,
            queue: if free {
                QueueMode::Free
            } else {
                QueueMode::Replace
            },
        },
    })
}

/// A `--use-item` word with a trailing `:free` asks for a free item (ADR-0047 section 2: it
/// takes effect at once and leaves the running action alone); the rest of the word, and
/// whether the suffix was there.
fn split_free(text: &str) -> (&str, bool) {
    match text.rsplit_once(':') {
        Some((body, last)) if last.trim().eq_ignore_ascii_case("free") => (body, true),
        _ => (text, false),
    }
}

/// Parses `TICK:#ACTOR:#ITEM:X:Y[:Z]` (metres) into a `UseItemAt`.
///
/// # Errors
///
/// A malformed word or an unknown actor or item.
pub fn parse_throw_at(
    text: &str,
    world: &World,
    view: &ModuleView,
    pending: &mut Pending,
) -> anyhow::Result<ScheduledCommand> {
    let parts: Vec<&str> = text.split(':').collect();
    if !(5..=6).contains(&parts.len()) {
        bail!("expected TICK:#ACTOR:#ITEM:X:Y[:Z], got `{text}`");
    }
    let actor = pending.entity(view, parts[1])?;
    let owners: &[EntityId] = if is_placeholder(actor) { &[] } else { &[actor] };
    let item = crate::module_inventory::resolve_item(world, parts[2], owners, pending)?;
    let metres = |w: &str| -> anyhow::Result<i64> {
        let v: f64 = w
            .trim()
            .parse()
            .with_context(|| format!("`{w}` is not a coordinate in metres"))?;
        if !v.is_finite() || v.abs() > 100_000.0 {
            bail!("`{w}` is out of range");
        }
        Ok((v * 1000.0).round() as i64)
    };
    let point = cotoroid_protocol::Position::new(
        metres(parts[3])?,
        metres(parts[4])?,
        parts.get(5).map_or(Ok(0), |z| metres(z))?,
    );
    Ok(ScheduledCommand {
        tick: tick_of(parts[0])?,
        id: CommandId(0),
        command: CoreCommand::UseItemAt {
            actor,
            item,
            point,
            queue: QueueMode::Replace,
        },
    })
}

/// Parses `TICK:#OBJ[:append]` into a `Security` or a `Bash`.
///
/// # Errors
///
/// A malformed word or an unknown object.
pub fn parse_lock_action(
    text: &str,
    view: &ModuleView,
    actor: EntityId,
    security: bool,
    pending: &mut Pending,
) -> anyhow::Result<ScheduledCommand> {
    let parts: Vec<&str> = text.split(':').collect();
    if !(2..=3).contains(&parts.len()) {
        bail!("expected TICK:#OBJ[:append], got `{text}`");
    }
    let queue = match parts.get(2) {
        None => QueueMode::Replace,
        Some(m) if m.eq_ignore_ascii_case("append") => QueueMode::Append,
        Some(m) if m.eq_ignore_ascii_case("replace") => QueueMode::Replace,
        Some(m) => bail!("`{m}` is not append or replace"),
    };
    let target = pending.entity(view, parts[1])?;
    Ok(ScheduledCommand {
        tick: tick_of(parts[0])?,
        id: CommandId(0),
        command: if security {
            CoreCommand::Security {
                actor,
                target,
                queue,
            }
        } else {
            CoreCommand::Bash {
                actor,
                target,
                queue,
            }
        },
    })
}

/// Parses `TICK:#ACTOR:POWER:#TARGET`.
///
/// # Errors
///
/// A malformed word or an unknown actor or target.
pub fn parse_cast(
    text: &str,
    view: &ModuleView,
    pending: &mut Pending,
) -> anyhow::Result<ScheduledCommand> {
    let parts: Vec<&str> = text.split(':').collect();
    if parts.len() != 4 {
        bail!("expected TICK:#ACTOR:POWER:#TARGET, got `{text}`");
    }
    let power: i32 = parts[2]
        .trim()
        .parse()
        .with_context(|| format!("`{}` is not a power row", parts[2]))?;
    Ok(ScheduledCommand {
        tick: tick_of(parts[0])?,
        id: CommandId(0),
        command: CoreCommand::CastPower {
            actor: pending.entity(view, parts[1])?,
            power,
            target: pending.entity(view, parts[3])?,
            queue: QueueMode::Replace,
        },
    })
}

/// Parses an attack mode: its name (`flurry`, `rapid-shot`, `power-attack`,
/// `critical-strike`, `sniper-shot`, `power-blast`; `_` or no separator
/// also work) or its place `0` to `5` in [`AttackMode::ALL`].
///
/// # Errors
///
/// Anything that is neither.
pub fn parse_attack_mode(word: &str) -> anyhow::Result<AttackMode> {
    if let Ok(n) = word.trim().parse::<usize>() {
        return AttackMode::ALL
            .get(n)
            .copied()
            .with_context(|| format!("`{word}` is not an attack mode (0 to 5)"));
    }
    let w = word.trim().to_ascii_lowercase().replace(['-', '_'], "");
    Ok(match w.as_str() {
        "flurry" => AttackMode::Flurry,
        "rapidshot" => AttackMode::RapidShot,
        "powerattack" => AttackMode::PowerAttack,
        "criticalstrike" => AttackMode::CriticalStrike,
        "snipershot" => AttackMode::SniperShot,
        "powerblast" => AttackMode::PowerBlast,
        _ => bail!(
            "`{word}` is not an attack mode (flurry, rapid-shot, power-attack, critical-strike, sniper-shot, power-blast)"
        ),
    })
}

/// The word of an attack mode (the inverse of [`parse_attack_mode`]).
#[must_use]
pub const fn attack_mode_word(mode: AttackMode) -> &'static str {
    match mode {
        AttackMode::RapidShot => "rapid-shot",
        AttackMode::PowerAttack => "power-attack",
        AttackMode::CriticalStrike => "critical-strike",
        AttackMode::SniperShot => "sniper-shot",
        AttackMode::PowerBlast => "power-blast",
        _ => "flurry",
    }
}

/// Parses `TICK:#ACTOR:#TARGET:MODE` into a `ModeAttack`.
///
/// # Errors
///
/// A malformed word, an unknown mode, or an unknown actor or target.
pub fn parse_mode_attack(
    text: &str,
    view: &ModuleView,
    pending: &mut Pending,
) -> anyhow::Result<ScheduledCommand> {
    let parts: Vec<&str> = text.split(':').collect();
    if parts.len() != 4 {
        bail!("expected TICK:#ACTOR:#TARGET:MODE, got `{text}`");
    }
    Ok(ScheduledCommand {
        tick: tick_of(parts[0])?,
        id: CommandId(0),
        command: CoreCommand::ModeAttack {
            actor: pending.entity(view, parts[1])?,
            target: pending.entity(view, parts[2])?,
            mode: parse_attack_mode(parts[3])?,
            queue: QueueMode::Replace,
        },
    })
}

/// Parses `TICK:#ACTOR:SKILL:#TARGET[:ITEM]` into a `UseSkill`.
///
/// # Errors
///
/// A malformed word or an unknown actor, target or item.
pub fn parse_use_skill(
    text: &str,
    world: &World,
    view: &ModuleView,
    pending: &mut Pending,
) -> anyhow::Result<ScheduledCommand> {
    let parts: Vec<&str> = text.split(':').collect();
    if !(4..=5).contains(&parts.len()) {
        bail!("expected TICK:#ACTOR:SKILL:#TARGET[:ITEM], got `{text}`");
    }
    let skill: i32 = parts[2]
        .trim()
        .parse()
        .with_context(|| format!("`{}` is not a skill row", parts[2]))?;
    let actor = pending.entity(view, parts[1])?;
    let target = pending.entity(view, parts[3])?;
    let item = match parts.get(4) {
        Some(t) if !t.trim().is_empty() => {
            let owners: &[EntityId] = if is_placeholder(actor) { &[] } else { &[actor] };
            Some(crate::module_inventory::resolve_item(
                world, t, owners, pending,
            )?)
        }
        _ => None,
    };
    Ok(ScheduledCommand {
        tick: tick_of(parts[0])?,
        id: CommandId(0),
        command: CoreCommand::UseSkill {
            actor,
            skill,
            target,
            item,
            queue: QueueMode::Replace,
        },
    })
}

/// Parses `TICK:#OBJ:ITEM` into an `AttachMine`.
///
/// # Errors
///
/// A malformed word or an unknown object or item.
pub fn parse_attach_mine(
    text: &str,
    world: &World,
    view: &ModuleView,
    actor: EntityId,
    pending: &mut Pending,
) -> anyhow::Result<ScheduledCommand> {
    let parts: Vec<&str> = text.split(':').collect();
    let [tick, target, item] = parts[..] else {
        bail!("expected TICK:#OBJ:ITEM, got `{text}`");
    };
    let target = pending.entity(view, target)?;
    let owners: &[EntityId] = if is_placeholder(actor) { &[] } else { &[actor] };
    let item = crate::module_inventory::resolve_item(world, item, owners, pending)?;
    Ok(ScheduledCommand {
        tick: tick_of(tick)?,
        id: CommandId(0),
        command: CoreCommand::AttachMine {
            actor,
            item,
            target,
            queue: QueueMode::Replace,
        },
    })
}

fn index_of(view: &ModuleView, id: EntityId) -> Option<usize> {
    view.entities.iter().position(|d| d.id == id)
}

/// The player-action commands of a script as headless Godot words
/// (`--use-item=TICK:ACTOR:ITEM:TARGET`, `--security=TICK:INDEX[:append]`,
/// `--bash=TICK:INDEX[:append]`, `--cast=TICK:ACTOR:POWER:TARGET`; indices
/// are descriptor indices, ITEM an item id).
#[must_use]
pub fn words(script: &[ScheduledCommand], view: &ModuleView) -> String {
    let suffix = |q: &QueueMode| {
        if *q == QueueMode::Append {
            ":append"
        } else {
            ""
        }
    };
    let mut out: Vec<String> = Vec::new();
    for c in script {
        let word = match &c.command {
            CoreCommand::UseItem {
                actor,
                item,
                target,
                ..
            } => index_of(view, *actor)
                .zip(index_of(view, *target))
                .map(|(a, t)| format!("use-item={}:{a}:{}:{t}", c.tick, item.0)),
            CoreCommand::UseItemAt {
                actor, item, point, ..
            } => index_of(view, *actor).map(|a| {
                let m = |v: i64| format!("{}", v as f64 / 1000.0);
                format!(
                    "throw-at={}:{a}:{}:{}:{}:{}",
                    c.tick,
                    item.0,
                    m(point.x_mm),
                    m(point.y_mm),
                    m(point.z_mm)
                )
            }),
            CoreCommand::Security { target, queue, .. } => {
                index_of(view, *target).map(|t| format!("security={}:{t}{}", c.tick, suffix(queue)))
            }
            CoreCommand::Bash { target, queue, .. } => {
                index_of(view, *target).map(|t| format!("bash={}:{t}{}", c.tick, suffix(queue)))
            }
            CoreCommand::CastPower {
                actor,
                power,
                target,
                ..
            } => index_of(view, *actor)
                .zip(index_of(view, *target))
                .map(|(a, t)| format!("cast={}:{a}:{power}:{t}", c.tick)),
            CoreCommand::ModeAttack {
                actor,
                target,
                mode,
                ..
            } => index_of(view, *actor)
                .zip(index_of(view, *target))
                .map(|(a, t)| {
                    format!("mode-attack={}:{a}:{t}:{}", c.tick, attack_mode_word(*mode))
                }),
            CoreCommand::UseSkill {
                actor,
                skill,
                target,
                item,
                ..
            } => index_of(view, *actor)
                .zip(index_of(view, *target))
                .map(|(a, t)| {
                    let item = item.map_or(String::new(), |i| format!(":{}", i.0));
                    format!("use-skill={}:{a}:{skill}:{t}{item}", c.tick)
                }),
            _ => None,
        };
        out.extend(word);
    }
    out.join(" ")
}

fn command_name(c: &CoreCommand) -> Option<&'static str> {
    Some(match c {
        CoreCommand::UseItem { .. } => "use_item",
        CoreCommand::UseItemAt { .. } => "use_item_at",
        CoreCommand::Security { .. } => "security",
        CoreCommand::Bash { .. } => "bash",
        CoreCommand::CastPower { .. } => "cast_power",
        CoreCommand::ModeAttack { .. } => "mode_attack",
        CoreCommand::UseSkill { .. } => "use_skill",
        CoreCommand::AttachMine { .. } => "attach_mine",
        _ => return None,
    })
}

/// One line per player-action fact.
#[must_use]
pub fn render_trace(events: &[CoreEvent], script: &[ScheduledCommand]) -> String {
    let mine: BTreeMap<CommandId, &'static str> = script
        .iter()
        .filter_map(|c| Some((c.id, command_name(&c.command)?)))
        .collect();
    let mut out = String::new();
    for e in events {
        match e {
            CoreEvent::CommandResult { tick, id, outcome } => {
                let Some(name) = mine.get(id) else { continue };
                let what = match outcome {
                    CommandOutcome::Accepted { action } => {
                        format!("accepted action {}", action.map_or(0, |a| a.0))
                    }
                    CommandOutcome::Rejected(r) => {
                        format!("rejected {}", cotoroid_core::control::reject_name(*r))
                    }
                    CommandOutcome::Superseded => "superseded".to_owned(),
                    _ => "other".to_owned(),
                };
                let _ = writeln!(
                    out,
                    "action: tick {} command {} {name} {what}",
                    tick.0, id.0
                );
            }
            CoreEvent::ItemUsed {
                tick,
                actor,
                item,
                base_item,
                spell,
                target,
                charges_left,
                stack_left,
                consumed,
                ..
            } => {
                let _ = writeln!(
                    out,
                    "action: tick {} #{} used item {} (base {base_item}) power {spell} at {}: charges left {charges_left}, stack left {stack_left}{}",
                    tick.0,
                    actor.index,
                    item.0,
                    target.map_or("-".to_owned(), |t| format!("#{}", t.index)),
                    if *consumed { ", spent" } else { "" },
                );
            }
            CoreEvent::UnlockAttempted {
                tick,
                actor,
                target,
                method,
                roll,
                bonus,
                dc,
                success,
            } => {
                let _ = writeln!(
                    out,
                    "action: tick {} #{} tried the lock of #{} by {method:?}: roll {} + {bonus} against {dc}: {}",
                    tick.0,
                    actor.index,
                    target.index,
                    roll.map_or("-".to_owned(), |r| r.to_string()),
                    if *success { "opened" } else { "held" },
                );
            }
            CoreEvent::SkillUsed {
                tick,
                actor,
                skill,
                target,
                roll,
                bonus,
                dc,
                effect,
            } => {
                let _ = writeln!(
                    out,
                    "action: tick {} #{} used skill {skill} on #{}: roll {} + {bonus} against {dc}: {effect:?}",
                    tick.0,
                    actor.index,
                    target.index,
                    roll.map_or("-".to_owned(), |r| r.to_string()),
                );
            }
            CoreEvent::LockChanged {
                tick,
                entity,
                locked,
                by,
            } => {
                let _ = writeln!(
                    out,
                    "action: tick {} lock of #{} now {} by {}",
                    tick.0,
                    entity.index,
                    if *locked { "locked" } else { "open" },
                    by.map_or("-".to_owned(), |b| format!("#{}", b.index)),
                );
            }
            CoreEvent::CastFailed {
                tick,
                caster,
                spell,
                reason,
                ..
            } => {
                let _ = writeln!(
                    out,
                    "action: tick {} cast of power {spell} by #{} failed: {}",
                    tick.0,
                    caster.index,
                    cotoroid_core::powers::failure_name(*reason)
                );
            }
            _ => {}
        }
    }
    out
}

/// What the load found about locks, hit points and traps (ADR-0030): counts.
#[must_use]
pub fn render_load(report: &cotoroid_core::LoadReport) -> String {
    let r = &report.use_actions;
    let traps = if r.traps.is_empty() {
        "none".to_owned()
    } else {
        r.traps
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut out = format!(
        "locks and traps: lock data on {} doors and placeables; locked at the load {} (naming a key {}, needing it {}, bashable {}); with hit points {}; trap objects (TrapFlag): {} [{traps}]
",
        r.lock_data,
        r.locked,
        r.keyed,
        r.key_required,
        r.bashable,
        r.with_hit_points,
        r.trap_total()
    );
    let d = &r.trap_detail;
    if d.total > 0 {
        let by_type = d
            .by_type
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(" ");
        let range =
            |r: Option<(i32, i32)>| r.map_or("-".to_owned(), |(lo, hi)| format!("{lo}..{hi}"));
        out.push_str(&format!(
            "trap detail: {} trapped objects; detectable {}, disarmable {}, one-shot {}, naming a faction {}, naming an OnTrapTriggered script {}; detect DC {}, disarm DC {}; by TrapType [{by_type}]
",
            d.total,
            d.detectable,
            d.disarmable,
            d.one_shot,
            d.with_faction,
            d.with_script,
            range(d.detect_dc),
            range(d.disarm_dc)
        ));
    }
    out
}

/// The counters of the player actions.
#[must_use]
pub fn render_stats(world: &World) -> String {
    let s = world.use_stats();
    let map = |m: &BTreeMap<String, u64>| {
        if m.is_empty() {
            "none".to_owned()
        } else {
            m.iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join(" ")
        }
    };
    let mut out = String::new();
    if let Some((p, (max_hp, max_fp))) = world
        .player()
        .and_then(|id| Some((world.sheet(id)?, world.max_vitality(id)?)))
    {
        let _ = writeln!(
            out,
            "player at the end: hit points {}/{}, Force points {}/{}",
            p.hit_points, max_hp, p.force_points, max_fp
        );
    }
    let _ = writeln!(
        out,
        "player actions: queued {}; refused {}",
        map(&s.commands),
        map(&s.refusals)
    );
    let _ = writeln!(
        out,
        "items used {} (charges {}, units {}, destroyed {}, gone at the effect {}); activation hooks {}; unmodelled {}",
        s.items_used,
        s.charges_spent,
        s.units_spent,
        s.items_consumed,
        s.items_gone,
        map(&s.activation_hooks),
        map(&s.unmodelled)
    );
    let _ = writeln!(
        out,
        "locks: {}; keys missing {}; rules unavailable {}; object hits {} for {} hit points, destroyed {}, hits on destroyed {}, damage effects ignored {}",
        map(&s.unlocks),
        s.keys_missing,
        s.rules_unavailable,
        s.object_hits,
        s.object_damage,
        s.objects_destroyed,
        s.damage_to_destroyed,
        s.effect_damage_ignored
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use cotoroid_protocol::{ActionId, ItemId, Tick, UnlockMethod};

    #[derive(Debug, Parser)]
    struct W {
        #[command(flatten)]
        flags: ActionFlags,
    }

    fn flags(args: &[&str]) -> ActionFlags {
        let mut argv = vec!["t"];
        argv.extend_from_slice(args);
        W::try_parse_from(argv).expect("parses").flags
    }

    #[test]
    fn the_flags_parse_and_ask_for_actions() {
        assert!(!flags(&[]).any());
        let f = flags(&[
            "--use-item",
            "5:#0:#21:#2",
            "--security",
            "6:#42",
            "--bash",
            "7:#21:append",
            "--cast",
            "8:#0:43:#10",
            "--lock",
            "#42",
            "--action-trace",
        ]);
        assert!(f.any());
        assert_eq!(
            (
                f.use_items.len(),
                f.security.len(),
                f.bash.len(),
                f.casts.len(),
                f.lock.len()
            ),
            (1, 1, 1, 1, 1)
        );
        assert!(flags(&["--action-trace"]).any());
        assert!(flags(&["--lock", "#1"]).any());
        assert!(flags(&["--throw-at", "5:#0:#21:2:0.5"]).any());
        assert!(flags(&["--give-item", "x:2"]).any());
    }

    #[test]
    fn a_free_suffix_is_split_off_the_use_item_word() {
        assert_eq!(split_free("5:#0:#21"), ("5:#0:#21", false));
        assert_eq!(split_free("5:#0:#21:#2"), ("5:#0:#21:#2", false));
        assert_eq!(split_free("5:#0:#21:free"), ("5:#0:#21", true));
        assert_eq!(split_free("5:#0:#21:#2:FREE"), ("5:#0:#21:#2", true));
    }

    #[test]
    fn bad_ticks_and_arity_are_errors_with_the_expected_form() {
        assert!(tick_of("12").is_ok());
        assert!(tick_of("x").is_err());
    }

    #[test]
    fn the_trace_names_results_uses_and_lock_attempts() {
        let script = vec![ScheduledCommand {
            tick: 5,
            id: CommandId(1),
            command: CoreCommand::Security {
                actor: EntityId::new(0, 0),
                target: EntityId::new(3, 0),
                queue: QueueMode::Replace,
            },
        }];
        let events = vec![
            CoreEvent::CommandResult {
                tick: Tick(5),
                id: CommandId(1),
                outcome: CommandOutcome::Accepted {
                    action: Some(ActionId(9)),
                },
            },
            CoreEvent::UnlockAttempted {
                tick: Tick(40),
                actor: EntityId::new(0, 0),
                target: EntityId::new(3, 0),
                method: UnlockMethod::Security,
                roll: Some(11),
                bonus: 7,
                dc: 18,
                success: true,
            },
            CoreEvent::LockChanged {
                tick: Tick(40),
                entity: EntityId::new(3, 0),
                locked: false,
                by: Some(EntityId::new(0, 0)),
            },
            CoreEvent::ItemUsed {
                tick: Tick(90),
                action: ActionId(10),
                actor: EntityId::new(0, 0),
                item: ItemId(21),
                base_item: 55,
                spell: 64,
                target: None,
                charges_left: 0,
                stack_left: 6,
                consumed: false,
            },
        ];
        let text = render_trace(&events, &script);
        assert!(
            text.contains("command 1 security accepted action 9"),
            "{text}"
        );
        assert!(
            text.contains("by Security: roll 11 + 7 against 18: opened"),
            "{text}"
        );
        assert!(text.contains("lock of #3 now open by #0"), "{text}");
        assert!(text.contains("used item 21 (base 55) power 64"), "{text}");
    }

    #[test]
    fn the_mode_and_skill_flags_parse_and_ask_for_actions() {
        let f = flags(&["--mode-attack", "5:#0:#1:flurry"]);
        assert!(f.any() && f.mode_attacks.len() == 1);
        let f = flags(&["--use-skill", "5:#0:7:#1", "--use-skill", "6:#0:5:#1:#3"]);
        assert!(f.any() && f.use_skills.len() == 2);
    }

    #[test]
    fn attack_mode_names_and_places_parse_and_round_trip() {
        for (n, mode) in AttackMode::ALL.into_iter().enumerate() {
            assert_eq!(parse_attack_mode(attack_mode_word(mode)).unwrap(), mode);
            assert_eq!(parse_attack_mode(&n.to_string()).unwrap(), mode);
        }
        assert_eq!(
            parse_attack_mode("Rapid_Shot").unwrap(),
            AttackMode::RapidShot
        );
        assert_eq!(
            parse_attack_mode("powerblast").unwrap(),
            AttackMode::PowerBlast
        );
        for bad in ["", "6", "-1", "whirlwind", "flurry!"] {
            assert!(parse_attack_mode(bad).is_err(), "{bad:?}");
        }
    }

    fn synthetic_loaded() -> cotoroid_core::LoadedModule {
        let m = cotoroid_core::synthetic::manager().expect("synthetic");
        cotoroid_core::load_module(&m, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
            .expect("module")
    }

    #[test]
    fn mode_attack_and_use_skill_words_parse_and_print_for_godot() {
        let l = synthetic_loaded();
        let view = l.world.module_view().expect("view");
        let mut pending = Pending::default();
        let a = parse_mode_attack("12:#0:#1:power-attack", view, &mut pending).expect("mode");
        assert_eq!(a.tick, 12);
        assert!(matches!(
            a.command,
            CoreCommand::ModeAttack {
                mode: AttackMode::PowerAttack,
                queue: QueueMode::Replace,
                ..
            }
        ));
        let b = parse_use_skill("13:#0:7:#1", &l.world, view, &mut pending).expect("skill");
        assert!(matches!(
            b.command,
            CoreCommand::UseSkill {
                skill: 7,
                item: None,
                ..
            }
        ));
        let c = parse_use_skill("14:#0:5:#1:#9", &l.world, view, &mut pending).expect("item");
        assert!(matches!(
            c.command,
            CoreCommand::UseSkill {
                skill: 5,
                item: Some(ItemId(9)),
                ..
            }
        ));
        assert_eq!(
            words(&[a, b, c], view),
            "mode-attack=12:0:1:power-attack use-skill=13:0:7:1 use-skill=14:0:5:1:9"
        );
        assert!(pending.is_empty());
        for bad in [
            "1:#0:#1",
            "1:#0:#1:flurry:x",
            "x:#0:#1:flurry",
            "1:#0:#1:nope",
        ] {
            assert!(parse_mode_attack(bad, view, &mut pending).is_err(), "{bad}");
        }
        for bad in ["1:#0:7", "1:#0:x:#1", "1:#0:7:#1:#2:#3", "1:#0:7:#abc"] {
            assert!(
                parse_use_skill(bad, &l.world, view, &mut pending).is_err(),
                "{bad}"
            );
        }
        // A target that names nothing in the load waits for its tick.
        let d = parse_mode_attack("1:#0:#999:flurry", view, &mut pending).expect("deferred");
        assert!(matches!(
            d.command,
            CoreCommand::ModeAttack { target, .. } if is_placeholder(target)
        ));
        assert_eq!(command_name(&d.command), Some("mode_attack"));
        assert_eq!(crate::module_deferred::flag_of(&d.command), "--mode-attack");
    }

    #[test]
    fn the_load_line_counts_locks_and_traps() {
        let line = render_load(&cotoroid_core::LoadReport::default());
        assert!(line.contains("trap objects (TrapFlag): 0 [none]"), "{line}");
    }
}
