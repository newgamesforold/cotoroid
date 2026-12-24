// SPDX-License-Identifier: GPL-3.0-or-later

//! Entity words that are resolved at the tick they fire.
//!
//! `module run` names entities in `--attack`, `--interact`, `--security`,
//! `--bash`, `--use-item`, `--cast`, `--take` and `--set-leader` by index
//! (`#N` / `N`) or by tag. A word that names an entity of the loaded module
//! is resolved when the command line is parsed, exactly as before. A word
//! that names nothing then is checked for shape only (empty words, `#abc`
//! and out-of-range indices are still errors at parse time) and kept as a
//! placeholder entity id; before the run, [`resolve`] finds the entity at
//! the command's tick, in the world as it is then (the entities of the load
//! plus the objects made at run time, see `World::created_descriptors`).
//!
//! The command keeps its place in the script and its id (the ids come from
//! `number_commands` over the whole script, placeholders included), so the
//! ids, and with them the run hashes, of every command are the same whether
//! its word resolves or not. A word that names no entity at its tick is
//! reported as one `refused:` line and the command is left out of the run
//! (its id is not reused). The core refuses what it cannot do with an
//! entity that exists (dead, out of reach, not a creature) as it always did.
//!
//! Resolution runs the same simulation up to the tick before the command:
//! `run_to` is the caller's own run (same script, dialogue replies, party
//! driver) on a clone of the starting world, so the world it returns is the
//! one the real run has at that tick. A probe that can be continued (it
//! returns the driver state, as a save does) is advanced from one tick of a
//! deferred command to the next, so the whole resolution costs one run to
//! the last such tick, not one run per tick; a caller whose
//! probe cannot be continued still gets a fresh run per tick.

use anyhow::bail;
use cotoroid_core::world_save::DriverState;
use cotoroid_core::{ScheduledCommand, World};
use cotoroid_protocol::{CoreCommand, EntityId, ItemId, ModuleView};

use crate::module_interact::resolve_target;

/// The `index` of a placeholder entity id; its `generation` is the position
/// of the word in [`Pending`].
pub const PENDING_INDEX: u32 = u32::MAX;

/// The entity words that could not be resolved at the load, in the order
/// the parsers met them.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Pending {
    words: Vec<String>,
    items: Vec<String>,
}

impl Pending {
    /// Resolves `word` against the loaded module (`#N`, `N` or a tag, as
    /// [`resolve_target`]). A word that names nothing there but has the shape
    /// of an entity word becomes a placeholder id, resolved later by
    /// [`resolve`].
    ///
    /// # Errors
    ///
    /// A word that cannot be an entity word: empty, `#` followed by
    /// something that is not a number, an index beyond `u32`, or containing
    /// a control character, `:` or `@`.
    pub fn entity(&mut self, view: &ModuleView, word: &str) -> anyhow::Result<EntityId> {
        if let Ok(id) = resolve_target(view, word) {
            return Ok(id);
        }
        check_shape(word)?;
        let slot = u32::try_from(self.words.len())
            .ok()
            .filter(|s| *s != u32::MAX)
            .ok_or_else(|| anyhow::anyhow!("too many entity words"))?;
        self.words.push(word.trim().to_owned());
        Ok(EntityId::new(PENDING_INDEX, slot))
    }

    /// An item word `item=NAME[/N]` (a tag or template resref, the Nth in the
    /// holder's pack, store or container) becomes a placeholder item id that
    /// [`resolve_item_name`] resolves at the tick the command fires. `None`
    /// when `word` is not of that form.
    pub fn item(&mut self, word: &str) -> Option<ItemId> {
        let name = word.trim().strip_prefix("item=")?;
        let slot = u32::try_from(self.items.len()).ok()?;
        self.items.push(name.trim().to_owned());
        Some(ItemId(ITEM_PLACEHOLDER_BASE + slot))
    }

    /// The name an item placeholder stands for.
    #[must_use]
    pub fn item_name(&self, id: ItemId) -> Option<&str> {
        let slot = id.0.checked_sub(ITEM_PLACEHOLDER_BASE)?;
        self.items.get(slot as usize).map(String::as_str)
    }

    /// Whether no word is waiting for its tick.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// The word a placeholder id stands for.
    #[must_use]
    pub fn word(&self, id: EntityId) -> Option<&str> {
        if id.index != PENDING_INDEX {
            return None;
        }
        self.words.get(id.generation as usize).map(String::as_str)
    }
}

/// The first id of the item placeholders made by [`Pending::item`].
pub const ITEM_PLACEHOLDER_BASE: u32 = 0xFFF0_0000;

/// Whether `id` is a placeholder made by [`Pending::entity`].
#[must_use]
pub fn is_placeholder(id: EntityId) -> bool {
    id.index == PENDING_INDEX && id.generation != u32::MAX
}

fn check_shape(word: &str) -> anyhow::Result<()> {
    let w = word.trim();
    if w.is_empty() {
        bail!("an entity word is empty");
    }
    if w.chars().any(char::is_control) || w.contains([':', '@']) {
        bail!("`{w}` is not an entity index or a tag");
    }
    let digits = w.strip_prefix('#').unwrap_or(w);
    let numeric = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
    if w.starts_with('#') && !numeric {
        bail!("`{w}` is not an entity index");
    }
    if numeric && digits.parse::<u32>().is_err() {
        bail!("`{w}` is not an entity index (out of range)");
    }
    Ok(())
}

/// Finds the entity a word names in `world` as it is now: the entities of
/// the loaded module, then the objects made at run time, by index (`#N` /
/// `N`) or by tag (ASCII case ignored); the first match wins. Destroyed or
/// dead entities still resolve (the core refuses the command itself). One
/// exception by index: when a body has faded and left a bag in its slot
/// (ADR-0025 amendment 6, the same index with the next generation), the word
/// names the bag, which is what is there now.
#[must_use]
pub fn resolve_at(world: &World, word: &str) -> Option<EntityId> {
    let w = word.trim();
    if let Some(found) = crate::live_names::resolve_entity_name(world, w) {
        return found;
    }
    let digits = w.strip_prefix('#').unwrap_or(w);
    let loaded = world.module_view().map(|v| v.entities.iter());
    let mut all = loaded
        .into_iter()
        .flatten()
        .chain(world.created_descriptors().iter());
    if let Ok(index) = digits.parse::<u32>() {
        let same: Vec<EntityId> = all.filter(|d| d.id.index == index).map(|d| d.id).collect();
        return same
            .iter()
            .copied()
            .filter(|id| world.contains(*id))
            .max_by_key(|id| id.generation)
            .or_else(|| same.first().copied());
    }
    all.find(|d| d.tag.as_deref().is_some_and(|t| t.eq_ignore_ascii_case(w)))
        .map(|d| d.id)
}

/// The entity fields of the commands the entity words feed.
pub(crate) fn entity_slots(command: &mut CoreCommand) -> Vec<&mut EntityId> {
    match command {
        CoreCommand::Attack { actor, target, .. }
        | CoreCommand::Interact { actor, target, .. }
        | CoreCommand::Security { actor, target, .. }
        | CoreCommand::Bash { actor, target, .. }
        | CoreCommand::UseItem { actor, target, .. }
        | CoreCommand::CastPower { actor, target, .. }
        | CoreCommand::ModeAttack { actor, target, .. }
        | CoreCommand::UseSkill { actor, target, .. }
        | CoreCommand::AttachMine { actor, target, .. } => vec![actor, target],
        CoreCommand::TakeAll { actor, container }
        | CoreCommand::CloseContainer { actor, container }
        | CoreCommand::TakeItem {
            actor, container, ..
        }
        | CoreCommand::PutItem {
            actor, container, ..
        } => vec![actor, container],
        CoreCommand::Buy { actor, store, .. } | CoreCommand::Sell { actor, store, .. } => {
            vec![actor, store]
        }
        CoreCommand::CloseStore { actor } => vec![actor],
        CoreCommand::UseItemAt { actor, .. } => vec![actor],
        CoreCommand::SetLeader { actor } => vec![actor],
        CoreCommand::Equip { actor, .. }
        | CoreCommand::Unequip { actor, .. }
        | CoreCommand::LevelUp { actor, .. }
        | CoreCommand::SetStealth { actor, .. } => vec![actor],
        _ => Vec::new(),
    }
}

/// The command-line flag a command comes from.
#[must_use]
pub const fn flag_of(command: &CoreCommand) -> &'static str {
    match command {
        CoreCommand::Attack { .. } => "--attack",
        CoreCommand::Interact { .. } => "--interact",
        CoreCommand::Security { .. } => "--security",
        CoreCommand::Bash { .. } => "--bash",
        CoreCommand::UseItem { .. } => "--use-item",
        CoreCommand::UseItemAt { .. } => "--throw-at",
        CoreCommand::CastPower { .. } => "--cast",
        CoreCommand::ModeAttack { .. } => "--mode-attack",
        CoreCommand::UseSkill { .. } => "--use-skill",
        CoreCommand::AttachMine { .. } => "--attach-mine",
        CoreCommand::TakeAll { .. } | CoreCommand::TakeItem { .. } => "--take",
        CoreCommand::PutItem { .. } => "--put",
        CoreCommand::CloseContainer { .. } => "--close-container",
        CoreCommand::SetLeader { .. } => "--set-leader",
        CoreCommand::Equip { .. } => "--equip",
        CoreCommand::Unequip { .. } => "--unequip",
        CoreCommand::LevelUp { .. } => "--level-up",
        CoreCommand::SetStealth { .. } => "--stealth",
        CoreCommand::Buy { .. } => "--buy",
        CoreCommand::Sell { .. } => "--sell",
        CoreCommand::CloseStore { .. } => "--close-store",
        CoreCommand::InstallUpgrade { .. } => "--install-upgrade",
        CoreCommand::RemoveUpgrade { .. } => "--remove-upgrade",
        CoreCommand::MoveIntent { .. } => "--move",
        CoreCommand::Steer { .. } => "--steer",
        CoreCommand::SelectReply { .. } => "--reply",
        CoreCommand::ChooseParty { .. } => "--party-select",
        CoreCommand::ChoosePlanet { .. } => "--galaxy-pick",
        _ => "command",
    }
}

fn placeholders(command: &CoreCommand) -> Vec<EntityId> {
    let mut c = command.clone();
    entity_slots(&mut c)
        .into_iter()
        .map(|s| *s)
        .filter(|s| is_placeholder(*s))
        .collect()
}

/// Whether a command still names an entity by placeholder.
#[must_use]
pub fn has_placeholder(command: &CoreCommand) -> bool {
    !placeholders(command).is_empty()
}

/// The words of the script that wait for their tick, one line.
#[must_use]
pub fn describe(script: &[ScheduledCommand], pending: &Pending) -> Option<String> {
    let mut items: Vec<String> = Vec::new();
    for c in script {
        let words: Vec<&str> = placeholders(&c.command)
            .into_iter()
            .filter_map(|p| pending.word(p))
            .collect();
        if !words.is_empty() {
            items.push(format!(
                "{} {} {}",
                flag_of(&c.command),
                c.tick,
                words.join(" ")
            ));
        }
    }
    if items.is_empty() {
        None
    } else {
        Some(format!(
            "deferred entity words ({}, resolved when their tick comes): {}",
            items.len(),
            items.join("; ")
        ))
    }
}

/// What [`resolve`] made of the script.
#[derive(Debug)]
pub struct Resolution {
    /// The script to run: placeholders replaced by the entities found, the
    /// commands whose word named nothing left out. Ids are the ones
    /// `number_commands` gave, so they may skip the left-out ones.
    pub script: Vec<ScheduledCommand>,
    /// One line per deferred command: `deferred:` (resolved) or `refused:`.
    pub lines: Vec<String>,
    /// Commands resolved.
    pub resolved: usize,
    /// Commands left out.
    pub refused: usize,
}

/// A probe run in progress: the world after some ticks and, when the run can
/// be continued, the driver state it ended with (what a save keeps).
#[derive(Debug)]
pub struct Probe {
    /// The world at the tick the probe reached.
    pub world: World,
    /// The reply driver at that tick; `None` when the run cannot be
    /// continued from here (the next probe starts again from the loaded
    /// world).
    pub driver: Option<DriverState>,
}

/// As [`resolve_probing`] with a probe that is always a fresh run from the
/// loaded world: `run_to(world, script, ticks)` runs the commands found so
/// far over `world` for `ticks` ticks. Costs one run per distinct tick.
///
/// # Errors
///
/// `run_to` fails.
pub fn resolve<F>(
    script: &[ScheduledCommand],
    pending: &Pending,
    world: &World,
    mut run_to: F,
    godot: &dyn Fn(&ScheduledCommand) -> Option<String>,
) -> anyhow::Result<Resolution>
where
    F: FnMut(World, &[ScheduledCommand], u64) -> anyhow::Result<World>,
{
    resolve_probing(
        script,
        pending,
        world,
        |p, live, ticks| {
            Ok(Probe {
                world: run_to(p.world, live, ticks)?,
                driver: None,
            })
        },
        godot,
    )
}

/// Replaces the placeholders of `script` with the entities their words name
/// at the tick of their command.
///
/// `world` is the world before the first step. `run_to(probe, script,
/// ticks)` advances `probe` with the commands found so far to the tick
/// `ticks` (the same run the caller will make). A probe returned with a
/// driver is continued for the next tick of a deferred command, so the
/// resolution costs one run to the last such tick (linear in the ticks, not
/// in the number of deferred ticks times the ticks); one returned without
/// is dropped and the next probe starts from a clone of `world`. `godot`
/// turns a resolved command into its headless Godot word, when it has one
/// (the load-time view has no descriptor index for an object made at run
/// time).
///
/// # Errors
///
/// `run_to` fails.
pub fn resolve_probing<F>(
    script: &[ScheduledCommand],
    pending: &Pending,
    world: &World,
    mut run_to: F,
    godot: &dyn Fn(&ScheduledCommand) -> Option<String>,
) -> anyhow::Result<Resolution>
where
    F: FnMut(Probe, &[ScheduledCommand], u64) -> anyhow::Result<Probe>,
{
    let mut state: Vec<Option<ScheduledCommand>> = script
        .iter()
        .map(|c| placeholders(&c.command).is_empty().then(|| c.clone()))
        .collect();
    let mut waiting: Vec<usize> = (0..script.len()).filter(|i| state[*i].is_none()).collect();
    waiting.sort_by_key(|i| (script[*i].tick, *i));
    let start = world.tick().0;
    let mut lines: Vec<String> = Vec::new();
    let (mut resolved, mut refused) = (0, 0);
    let mut probe: Option<Probe> = None;
    let mut at = 0;
    while at < waiting.len() {
        let tick = script[waiting[at]].tick;
        let end = waiting[at..]
            .iter()
            .position(|i| script[*i].tick != tick)
            .map_or(waiting.len(), |n| at + n);
        let group = &waiting[at..end];
        at = end;
        // The world just before the step of `tick`.
        let before: &World = if tick.saturating_sub(1) <= start {
            world
        } else {
            let live: Vec<ScheduledCommand> = state.iter().flatten().cloned().collect();
            let from = match probe.take() {
                Some(p) if p.driver.is_some() => p,
                _ => Probe {
                    world: world.clone(),
                    driver: None,
                },
            };
            &probe.insert(run_to(from, &live, tick - 1)?).world
        };
        for &i in group {
            let original = &script[i];
            let mut command = original.command.clone();
            let mut missing: Option<String> = None;
            let mut found: Vec<String> = Vec::new();
            for slot in entity_slots(&mut command) {
                if !is_placeholder(*slot) {
                    continue;
                }
                let word = pending.word(*slot).unwrap_or_default().to_owned();
                match resolve_at(before, &word) {
                    Some(id) => {
                        found.push(format!("`{word}` -> #{}.{}", id.index, id.generation));
                        *slot = id;
                    }
                    None => {
                        missing = Some(word);
                        break;
                    }
                }
            }
            let flag = flag_of(&original.command);
            if let Some(word) = missing {
                refused += 1;
                lines.push(format!(
                    "refused: {flag} at tick {tick}: `{word}` names no entity at that tick; command {} is not sent, the run continues",
                    original.id.0
                ));
                continue;
            }
            let cmd = ScheduledCommand {
                tick,
                id: original.id,
                command,
            };
            resolved += 1;
            let word = godot(&cmd).map_or_else(
                || {
                    "no Godot word (the entity has no descriptor index in the load-time view)"
                        .to_owned()
                },
                |w| format!("Godot word {w}"),
            );
            lines.push(format!(
                "deferred: {flag} at tick {tick}: {} (command {}); {word}",
                found.join(", "),
                cmd.id.0
            ));
            state[i] = Some(cmd);
        }
    }
    Ok(Resolution {
        script: state.into_iter().flatten().collect(),
        lines,
        resolved,
        refused,
    })
}

/// The headless Godot word of one command, by the printers of its flag, if
/// the load-time `view` has the entities it names.
#[must_use]
pub fn godot_word(c: &ScheduledCommand, view: &ModuleView) -> Option<String> {
    let one = std::slice::from_ref(c);
    [
        crate::module_combat::attack_words(one, view),
        crate::module_interact::interact_words(one, view),
        crate::module_actions::words(one, view),
        crate::module_inventory::take_words(one, view),
        crate::module_party::set_leader_words(one, view),
    ]
    .into_iter()
    .find(|w| !w.is_empty())
    .map(|w| format!("{}={w}", flag_of(&c.command)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shape_check_accepts_indices_and_tags_and_refuses_the_rest() {
        for ok in ["#262", "262", " #0 ", "end_reinforce1", "Some Tag"] {
            assert!(check_shape(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "  ",
            "#",
            "#abc",
            "#12x",
            "99999999999",
            "a:b",
            "a@b",
            "a\nb",
        ] {
            assert!(check_shape(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn placeholders_are_recognised_and_map_back_to_their_words() {
        let mut p = Pending::default();
        let l = cotoroid_core::load_module(
            &cotoroid_core::synthetic::manager().unwrap(),
            cotoroid_core::synthetic::SYNTHETIC_MODULE,
            0,
        )
        .unwrap();
        let view = l.world.module_view().unwrap();
        let a = p.entity(view, "#262").unwrap();
        let b = p.entity(view, "end_reinforce1").unwrap();
        assert!(is_placeholder(a) && is_placeholder(b));
        assert_eq!(p.word(a), Some("#262"));
        assert_eq!(p.word(b), Some("end_reinforce1"));
        assert!(!is_placeholder(EntityId::new(3, 0)));
        assert!(!is_placeholder(EntityId::new(u32::MAX, u32::MAX)));
        assert_eq!(p.word(EntityId::new(3, 0)), None);
        assert!(p.entity(view, "#abc").is_err());
    }
}
