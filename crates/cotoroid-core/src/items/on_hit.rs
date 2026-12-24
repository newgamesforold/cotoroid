// SPDX-License-Identifier: GPL-3.0-or-later

//! The on-hit item property (`specs/items.md` section 17).
//!
//! `ITEM_PROPERTY_ON_HIT_PROPERTIES` sits on a weapon. When a hit of the
//! wielder lands, each such property of the weapon of the hand that struck
//! (the main-hand weapon or the creature's natural weapon; the left-hand
//! item for an off-hand attack; a property that waits for an
//! upgrade counts while it is installed) is tried on the target:
//!
//! 1. The **subtype** is a row of `iprp_onhit.2da`; its label names the
//!    effect: sleep, stun, paralyze, confusion, fear, slow, instant death and
//!    item poison are built, and ability drain: a Reflex
//!    save, then -1 to the ability the parameter names for 30 s. The two slay
//!    rows are counted, not applied (slay alignment group requests nothing;
//!    slay racial group is unresolved).
//! 2. The **cost value** is the saving throw's difficulty: the `value` of the
//!    row of `iprp_onhitcost.2da` or `iprp_onhitdc.2da` the cost table names.
//! 3. The **parameter** is read through the table the row's `param1resref`
//!    names in `iprp_paramtable.2da`: a row of `iprp_onhitdur.2da` gives the
//!    chance (per cent) and the rounds of a timed effect; a row of
//!    `poison.2da` is the poison type and gives its duration in seconds.
//! 4. A timed effect needs a positive chance and a positive number of rounds.
//!    With a chance under 100 a d100 is rolled first (the effect is
//!    tried on a roll of at most the chance; a failed chance makes no save),
//!    then the target makes a saving throw against the difficulty and an
//!    effect is applied only when it fails. The save is Will for sleep, stun,
//!    confusion, fear and slow, Fortitude for paralysis, Reflex for drain; it
//!    succeeds when the total reaches the difficulty, a natural 1 or 20 does
//!    not decide it. Item poison and instant death make no save. One
//!    duration round is 6 s. Both rolls are drawn from the combat
//!    stream. The properties are tried after the damage, from the weapon of
//!    the hand that struck, whether or not the hit did damage or the target
//!    lived.
//!
//! The effect is an ordinary effect (applied by the creator = the wielder),
//! so an immunity of the target stops it as it stops the same effect from a
//! power, and the event stream shows `SavingThrowRolled`, `EffectApplied`.

use crate::combat::dice::StreamDomain;
use cotoroid_protocol::{EffectDuration, EntityId, SaveKind, SaveResult};

use super::properties::ON_HIT;
use crate::effects::{EffectKind, StateKind};
use crate::use_actions::ItemProp;
use crate::world::World;

/// Ticks to a second.
const TICKS_PER_SECOND: u64 = 60;

/// One duration round of a timed on-hit effect: six
/// seconds, whatever the length of the attack round (3 s).
const ON_HIT_ROUND_TICKS: u64 = 6 * TICKS_PER_SECOND;

/// How long an ability drain lasts.
const DRAIN_SECONDS: u64 = 30;

/// What a label of `iprp_onhit.2da` does to the target.
struct Plan {
    kind: EffectKind,
    duration: Span,
    /// The saving throw the dispatcher makes; `None` for item poison and
    /// instant death, which make none.
    save: Option<SaveKind>,
    /// `SAVING_THROW_TYPE_*` by name and fallback.
    save_type: (&'static str, i32),
}

/// How long the effect lasts.
#[derive(Clone, Copy)]
enum Span {
    /// The rounds of the `iprp_onhitdur.2da` row the parameter names.
    Rounds,
    /// The seconds of the `poison.2da` row the parameter names.
    PoisonSeconds,
    /// A fixed number of seconds (ability drain).
    Seconds(u64),
    /// Acts once.
    Instant,
}

/// The effect a label stands for, or `None` for a label that is
/// not built.
fn plan_of(label: &str, param: i32) -> Option<Plan> {
    let (kind, duration, save, save_type) = match label {
        "sleep" => (
            EffectKind::State(StateKind::Sleep),
            Span::Rounds,
            Some(SaveKind::Will),
            ("SAVING_THROW_TYPE_MIND_AFFECTING", 10),
        ),
        "stun" => (
            EffectKind::State(StateKind::Stunned),
            Span::Rounds,
            Some(SaveKind::Will),
            ("SAVING_THROW_TYPE_NONE", 0),
        ),
        "paralyze" => (
            EffectKind::State(StateKind::Paralyze),
            Span::Rounds,
            Some(SaveKind::Fortitude),
            ("SAVING_THROW_TYPE_PARALYSIS", 18),
        ),
        "confusion" => (
            EffectKind::Confused,
            Span::Rounds,
            Some(SaveKind::Will),
            ("SAVING_THROW_TYPE_MIND_AFFECTING", 10),
        ),
        "fear" => (
            EffectKind::Frightened,
            Span::Rounds,
            Some(SaveKind::Will),
            ("SAVING_THROW_TYPE_FEAR", 8),
        ),
        "slow" => (
            EffectKind::Slow,
            Span::Rounds,
            Some(SaveKind::Will),
            ("SAVING_THROW_TYPE_NONE", 0),
        ),
        "instant_death" => (
            EffectKind::Death,
            Span::Instant,
            None,
            ("SAVING_THROW_TYPE_DEATH", 4),
        ),
        "itempoison" => (
            EffectKind::Poison { poison_type: param },
            Span::PoisonSeconds,
            None,
            ("SAVING_THROW_TYPE_POISON", 12),
        ),
        "abilitydrain" | "ability_drain" => (
            EffectKind::AbilityDecrease {
                ability: param,
                amount: 1,
            },
            Span::Seconds(DRAIN_SECONDS),
            Some(SaveKind::Reflex),
            ("SAVING_THROW_TYPE_NONE", 0),
        ),
        _ => return None,
    };
    Some(Plan {
        kind,
        duration,
        save,
        save_type,
    })
}

impl World {
    /// The on-hit properties of the weapon of `attacker`'s hand, with the
    /// upgrade gates applied.
    fn on_hit_properties(&self, attacker: EntityId, off_hand: bool) -> Vec<ItemProp> {
        let Some(weapon) = self.hand_item(attacker, off_hand) else {
            return Vec::new();
        };
        let Some(item) = self.items.store.get(weapon) else {
            return Vec::new();
        };
        let id = self.script_constant(ON_HIT.0, ON_HIT.1);
        let mut props = self.live_props(item);
        props.retain(|p| p.name == id);
        props
    }

    /// Tries the on-hit properties of `attacker`'s weapon on `target`, after
    /// a hit landed and its damage was done (see the module docs). The
    /// properties are tried whatever the damage was and whether the target
    /// survived it. Draws nothing when the weapon has
    /// none.
    pub(crate) fn apply_on_hit_properties(
        &mut self,
        attacker: EntityId,
        target: EntityId,
        off_hand: bool,
    ) {
        for p in self.on_hit_properties(attacker, off_hand) {
            self.try_on_hit(attacker, target, &p);
        }
    }

    fn try_on_hit(&mut self, attacker: EntityId, target: EntityId, p: &ItemProp) {
        let stat = std::sync::Arc::clone(&self.items.stat);
        let meanings = stat.table.meanings();
        let Some(row) = meanings.on_hit(p.subtype).cloned() else {
            self.count_property("property:no_meaning");
            return;
        };
        let param = p.param1_value.unwrap_or(0);
        let Some(plan) = plan_of(&row.label, param) else {
            self.count_property(&format!("property:ON_HIT_{}", row.label));
            return;
        };
        // The difficulty is the `value` of the cost row the property names
        // (10, 14, 18, 22 or 100 in the content), not the row number.
        let Some(dc) = self.prop_value(p) else {
            self.count_property("property:no_value");
            return;
        };
        let table = row
            .param_table
            .and_then(|t| meanings.param_table(t))
            .map(str::to_owned);
        let (chance, ticks) = match plan.duration {
            Span::Instant => (100, 0),
            Span::Seconds(s) => (100, s * TICKS_PER_SECOND),
            Span::Rounds => {
                let found = (table.as_deref() == Some("iprp_onhitdur"))
                    .then(|| meanings.on_hit_duration(param))
                    .flatten()
                    .and_then(|d| Some((d.chance?, d.rounds?)));
                let Some((chance, rounds)) = found else {
                    self.count_property("property:on_hit_no_duration");
                    return;
                };
                // A timed property needs a positive chance and a
                // positive duration.
                if chance <= 0 || rounds <= 0 {
                    self.count_property("property:on_hit_no_duration");
                    return;
                }
                (
                    chance,
                    u64::try_from(rounds).unwrap_or(0) * ON_HIT_ROUND_TICKS,
                )
            }
            Span::PoisonSeconds => {
                let found = (table.as_deref() == Some("poison"))
                    .then(|| meanings.poison_seconds(param))
                    .flatten();
                let Some(seconds) = found else {
                    self.count_property("property:on_hit_no_duration");
                    return;
                };
                (
                    100,
                    u64::try_from(seconds.max(0)).unwrap_or(0) * TICKS_PER_SECOND,
                )
            }
        };
        // The chance comes before the save; a failed chance makes no save.
        if chance < 100 {
            self.open_pair_die(StreamDomain::OnHit, attacker, target);
            let roll = self.combat.dice.roll(100);
            if i64::from(roll) > i64::from(chance) {
                self.count_property("property:on_hit_chance_failed");
                return;
            }
        }
        if let Some(save) = plan.save {
            let save_type = self.script_constant(plan.save_type.0, plan.save_type.1);
            // The total must reach the difficulty; a natural 1 or 20
            // does not decide it.
            let Some(result) = self.saving_throw_plain(target, Some(attacker), save, dc, save_type)
            else {
                return;
            };
            if result != SaveResult::Failed {
                self.count_property("property:on_hit_resisted");
                return;
            }
        }
        let duration = match plan.duration {
            Span::Instant => EffectDuration::Instant,
            _ => EffectDuration::Temporary,
        };
        // The request is made whether or not the hit
        // killed, chance and save included, but a lasting effect is
        // not delivered to a dead target, so a revived creature carries
        // nothing from the hit that killed it.
        if !matches!(plan.duration, Span::Instant) && self.is_dead(target) {
            self.count_property("property:on_hit_dead_target");
            return;
        }
        // Item poison skips the dispatcher's save
        // above, but a hit that delivers it makes the poison's own
        // Fortitude save against its row's `dc_save`, as a script's poison
        // does; a failed save takes hold and acts at once (tick 1). A target
        // already poisoned makes no save: the poison is dropped.
        let poison = match plan.kind {
            EffectKind::Poison { poison_type } => Some(poison_type),
            _ => None,
        };
        if self.already_poisoned(target, &plan.kind) {
            self.count_property("property:on_hit_refused");
            return;
        }
        if poison.is_some() && self.poison_saved_against(target, &plan.kind) {
            self.count_property("property:on_hit_resisted");
            return;
        }
        let applied = self.test_apply_effect(target, plan.kind, duration, ticks, Some(attacker));
        if let (Some(_), Some(poison_type)) = (applied, poison)
            && self.poison_row(poison_type).is_some()
        {
            self.poison_act(target, poison_type, Some(attacker));
        }
        if applied.is_some() || matches!(plan.duration, Span::Instant) {
            self.count_property("property:on_hit_applied");
        } else {
            self.count_property("property:on_hit_refused");
        }
    }
}
