// SPDX-License-Identifier: GPL-3.0-or-later

//! **Preview-only.** The cast bench (`smoke/cast_bench.tscn`): a running
//! module world is marked once and put back before every cast, so one Force
//! power can be cast at the same target over and over and the whole result
//! (the caster's clips, the power's effects, the target's reaction and its
//! status looks) is seen on a loop. Nothing here is a game rule and nothing
//! a player's game reaches; the core is not changed, only replaced by its
//! own earlier copy.

use cotoroid_core::World;
use cotoroid_rules::FORCE_POWER_USER_TYPE;

use super::Stepper;

impl Stepper {
    /// Teaches the leader every Force power of the profile's `spells` table
    /// (`usertype` 1) and fills its Force points to `force_points` (its
    /// maximum too, when that is lower). Returns how many powers were new.
    pub fn bench_teach_all_powers(&mut self, force_points: i32) -> usize {
        let Some(leader) = self.leader() else {
            return 0;
        };
        let rows: Vec<i32> = self
            .world
            .rules()
            .map(|r| {
                r.spells
                    .iter()
                    .filter(|s| s.user_type == Some(FORCE_POWER_USER_TYPE))
                    .filter_map(|s| i32::try_from(s.id.0).ok())
                    .collect()
            })
            .unwrap_or_default();
        let taught = rows
            .into_iter()
            .filter(|&row| self.world.learn_power(leader, row))
            .count();
        self.world.fill_force_points(leader, force_points);
        self.forget_affordances();
        taught
    }

    /// Gives the leader a lightsaber from the profile's item templates
    /// ([`World::lightsaber_template`]) and puts it in the right hand, so
    /// the saber throws can be cast on the effects board. Returns the
    /// template's name, or "" when there is none or it could not be held.
    pub fn bench_arm_lightsaber(&mut self) -> String {
        let Some(leader) = self.leader() else {
            return String::new();
        };
        let Some(template) = self.world.lightsaber_template() else {
            return String::new();
        };
        let Ok(item) = self.world.create_item_on(&template, leader, 1) else {
            return String::new();
        };
        let held = self
            .world
            .equip_item(leader, item, cotoroid_core::items::slots::RIGHT_WEAPON)
            .is_ok();
        self.forget_affordances();
        if held { template } else { String::new() }
    }

    /// Makes the creature in slot `index` stop acting on its own (the
    /// effects board's cast target): see `World::make_inert`.
    pub fn bench_make_inert(&mut self, index: usize) -> bool {
        let Some(id) = self.slots.get(index).copied() else {
            return false;
        };
        let done = self.world.make_inert(id);
        self.forget_affordances();
        done
    }

    /// A copy of the world as it is now, to be put back by
    /// [`Self::bench_restore`].
    #[must_use]
    pub fn bench_mark(&self) -> World {
        self.world.clone()
    }

    /// Puts back a world from [`Self::bench_mark`]: the clock goes back
    /// with it, and every command, path, clip and cast the stepper held for
    /// the later world is dropped.
    pub fn bench_restore(&mut self, world: World) {
        self.world = world;
        let snapshot = self.world.snapshot();
        self.previous = snapshot.clone();
        self.current = snapshot;
        self.accumulator = 0;
        self.pending.clear();
        self.schedule.clear();
        self.deferred_replies.clear();
        self.paths.clear();
        self.animations.clear();
        self.casts.clear();
        self.cast_holds.clear();
        self.forget_affordances();
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Stepper, StepperConfig};

    #[test]
    fn a_restored_mark_puts_the_clock_and_the_world_back() {
        let mut s = Stepper::new(StepperConfig::new(7));
        s.advance(0.5);
        let mark = s.bench_mark();
        let marked_tick = s.tick();
        let marked = cotoroid_core::world_save::snapshot_hash(&mark).expect("hash");
        s.advance(2.0);
        assert!(s.tick() > marked_tick);
        s.bench_restore(mark);
        assert_eq!(s.tick(), marked_tick);
        assert_eq!(
            cotoroid_core::world_save::snapshot_hash(&s.world).expect("hash"),
            marked
        );
        // The stepper carries on from the restored world.
        s.advance(0.5);
        assert!(s.tick() > marked_tick);
    }

    #[test]
    fn a_world_without_rules_teaches_nothing() {
        let mut s = Stepper::new(StepperConfig::new(7));
        assert_eq!(s.bench_teach_all_powers(50), 0);
    }

    #[test]
    fn a_world_without_items_arms_no_saber() {
        let mut s = Stepper::new(StepperConfig::new(7));
        assert_eq!(s.bench_arm_lightsaber(), "");
    }
}
