// SPDX-License-Identifier: GPL-3.0-or-later

//! Verification words of the headless smoke scenes that name an entity which
//! does not exist at load time, and the automatic level-up policy (session
//! 33b, the protocol v19 end-to-end check). Glue only: the stepper holds the
//! logic (`stepper/words.rs`) and the core validates every command.
//!
//! An entity word is `N` (a frontend entity index that must exist now) or
//! `#N` (the entity handle with index `N`, generation 0, as `cotoroid-cli
//! module run` uses for `--set-leader 7950:#261` and `--interact
//! 8050:#32@#261`).

use godot::prelude::*;

use super::{CotoroidWorld, saturating_i64};
use crate::stepper::EntityWord;

fn word(text: &GString) -> Option<EntityWord> {
    EntityWord::parse(&text.to_string())
}

#[godot_api(secondary)]
impl CotoroidWorld {
    /// Schedules an `Interact` with the entity word `target` at core tick
    /// `tick`, by the entity word `actor` (the leader when empty). Same
    /// meaning as `cotoroid-cli module run --interact TICK:TARGET[:append]
    /// [@ACTOR]`. Returns the command's id, or -1 (a bad word, an index that
    /// names no entity, no leader).
    #[func]
    fn schedule_interact_word(
        &mut self,
        tick: i64,
        target: GString,
        append: bool,
        actor: GString,
    ) -> i64 {
        let (Some(s), Ok(tick), Some(target)) =
            (self.stepper.as_mut(), u64::try_from(tick), word(&target))
        else {
            return -1;
        };
        let actor = if actor.is_empty() {
            None
        } else {
            let Some(a) = word(&actor) else {
                return -1;
            };
            Some(a)
        };
        s.schedule_interact_word(tick, target, append, actor)
            .map_or(-1, |id| saturating_i64(id.0))
    }

    /// Schedules an `Attack` of the leader on the entity word `target` at
    /// core tick `tick` (`--attack TICK:#LEADER:TARGET[:append]`). Returns the
    /// command's id, or -1.
    #[func]
    fn schedule_attack_word(&mut self, tick: i64, target: GString, append: bool) -> i64 {
        let (Some(s), Ok(tick), Some(target)) =
            (self.stepper.as_mut(), u64::try_from(tick), word(&target))
        else {
            return -1;
        };
        s.schedule_attack_word(tick, target, append)
            .map_or(-1, |id| saturating_i64(id.0))
    }

    /// Schedules a `SetLeader` for the entity word `target` at core tick
    /// `tick` (`--set-leader TICK:TARGET`). Returns the command's id, or -1.
    #[func]
    fn schedule_set_leader_word(&mut self, tick: i64, target: GString) -> i64 {
        let (Some(s), Ok(tick), Some(target)) =
            (self.stepper.as_mut(), u64::try_from(tick), word(&target))
        else {
            return -1;
        };
        s.schedule_set_leader_word(tick, target)
            .map_or(-1, |id| saturating_i64(id.0))
    }

    /// Schedules a `SelectReply` for node number `node` with offered-reply
    /// index `reply` at core tick `tick`, sent by the leader of that tick (what
    /// `cotoroid-cli module run --dialogue-choose` does; its `--reply` words
    /// replay through this). Ids continue in call order. Returns the id, or -1.
    #[func]
    fn schedule_reply_leader(&mut self, tick: i64, node: i64, reply: i64) -> i64 {
        let (Some(s), Ok(tick), Ok(node), Ok(reply)) = (
            self.stepper.as_mut(),
            u64::try_from(tick),
            u64::try_from(node),
            u32::try_from(reply),
        ) else {
            return -1;
        };
        saturating_i64(s.schedule_reply_by_leader(tick, node, reply).0)
    }

    /// Turns the automatic level-up policy on or off (`--level-up auto` of
    /// `cotoroid-cli module run`). A run setting: call it before the first
    /// tick.
    #[func]
    fn set_level_up_auto(&mut self, on: bool) {
        if let Some(s) = self.stepper.as_mut() {
            s.set_level_up_automatic(on);
        }
    }

    /// Whether the automatic level-up policy is on.
    #[func]
    fn level_up_auto(&self) -> bool {
        self.stepper
            .as_ref()
            .is_some_and(|s| s.level_up_automatic())
    }
}
