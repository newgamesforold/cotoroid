// SPDX-License-Identifier: GPL-3.0-or-later

//! `Query::AttackPreview` (ADR-0047 section 5): what one attack of an actor
//! on a target would do, worked out without rolling.
//!
//! The preview reads [`World::attack_inputs`], the same function
//! `start_round` rolls from, and the odds come from [`resolve::odds_with`], which
//! shares [`resolve::natural_hits`] and [`resolve::damage_total`] with
//! [`resolve::resolve_with_extra`]. It draws no die, takes no counter and changes
//! no state. Damage is before the target's resistance and immunity, as the
//! `total` of a resolved roll is.

use cotoroid_protocol::{
    AttackMode, AttackPreviewRefusal, AttackPreviewView, AttackRefusal, DamageRange, EntityId,
    PreviewTerm, PreviewTermKind,
};

use super::resolve;
use crate::effects::rules::AttackEffects;
use crate::world::{World, movable};

impl World {
    /// `Query::AttackPreview`: the first main-hand attack of the round
    /// `actor` would start on `target` with its weapon and `mode`.
    ///
    /// # Errors
    ///
    /// The actor or target is unknown, `Attack` would refuse the target, or
    /// the mode does not fit the actor (no rank of it, or the wrong kind of
    /// weapon).
    pub fn attack_preview(
        &self,
        actor: EntityId,
        target: EntityId,
        mode: Option<AttackMode>,
    ) -> Result<AttackPreviewView, AttackPreviewRefusal> {
        if !self.entities.get(&actor).is_some_and(|e| movable(e.kind)) {
            return Err(AttackPreviewRefusal::UnknownActor);
        }
        if !self.entities.contains_key(&target) {
            return Err(AttackPreviewRefusal::UnknownTarget);
        }
        if let Some(r) = self.attack_refusal(actor, target, true) {
            return Err(AttackPreviewRefusal::Attack(r));
        }
        let mode = match mode {
            Some(m) => Some(
                self.validate_mode(actor, m)
                    .map_err(|_| AttackPreviewRefusal::Attack(AttackRefusal::ModeUnavailable))?,
            ),
            None => None,
        };
        let weapon = self.weapon_profile(actor);
        let inputs = self.attack_inputs(actor, target, &weapon, mode);
        let attacks = u32::try_from(inputs.specs.len()).unwrap_or(u32::MAX);
        let Some(spec) = inputs.specs.first() else {
            return Err(AttackPreviewRefusal::UnknownActor);
        };
        let fx = inputs.fx.for_weapon(spec.weapon.damage_type);
        let odds = resolve::odds_full(
            &spec.weapon,
            &spec.bonus,
            &inputs.defence,
            &spec.damage,
            &inputs.fx,
            &spec.extra,
            &spec.bonus_damage,
        );
        let mut terms: Vec<PreviewTerm> = spec
            .bonus
            .iter()
            .map(|m| PreviewTerm {
                kind: PreviewTermKind::Attack,
                source: Some(m.source),
                value: m.value,
            })
            .collect();
        terms.extend(inputs.defence.iter().map(|m| PreviewTerm {
            kind: PreviewTermKind::Defence,
            source: Some(m.source),
            value: m.value,
        }));
        let miss_percent = u32::try_from(inputs.fx.miss_percent.clamp(0, 100)).unwrap_or(0);
        if miss_percent > 0 {
            terms.push(PreviewTerm {
                kind: PreviewTermKind::MissChance,
                source: None,
                value: i32::try_from(miss_percent).unwrap_or(100),
            });
        }
        terms.extend(deflection_term(&fx));
        let range = |(min, max): (i32, i32)| DamageRange { min, max };
        Ok(AttackPreviewView {
            actor,
            target,
            mode: mode.map(|m| m.mode),
            ranged: spec.weapon.ranged,
            hit_percent: odds.hit_percent,
            attack_bonus: resolve::sum(&spec.bonus),
            defence: resolve::sum(&inputs.defence),
            needed_roll: odds.needed_roll,
            miss_percent,
            assured: inputs.fx.assured,
            deflected: fx.deflected,
            damage: range(odds.damage),
            threat_from: u32::try_from(21 - spec.weapon.threat.clamp(1, 20)).unwrap_or(20),
            critical_multiplier: spec.weapon.multiplier.max(1),
            critical_damage: range(odds.critical_damage),
            critical_percent: odds.critical_percent,
            attacks,
            terms,
        })
    }
}

/// The term that says the defender may deflect the bolt, so
/// that a hit chance that falls through the roll has a reason shown.
fn deflection_term(fx: &AttackEffects) -> Option<PreviewTerm> {
    fx.deflection.map(|value| PreviewTerm {
        kind: PreviewTermKind::Deflection,
        source: None,
        value,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_defender_who_may_deflect_adds_a_term_with_its_bonus() {
        let none = AttackEffects::default();
        assert_eq!(deflection_term(&none), None);
        let fx = AttackEffects {
            deflection: Some(9),
            ..AttackEffects::default()
        };
        let t = deflection_term(&fx).unwrap();
        assert_eq!(
            (t.kind, t.source, t.value),
            (PreviewTermKind::Deflection, None, 9)
        );
    }
}
