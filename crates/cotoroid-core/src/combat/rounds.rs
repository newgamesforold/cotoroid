// SPDX-License-Identifier: GPL-3.0-or-later

//! What one combat round holds (ADR-0022 amendments 12 and
//! 13, `specs/combat.md` section 13): one main-hand attack, the off-hand
//! attack of a second weapon or a double weapon with the two-weapon
//! penalties by feat, the six attack modes with their ranks, and initiative
//! when a fight starts.
//!
//! # The attacks of a round, in resolution (and draw) order
//!
//! 1. the main hand's attack;
//! 2. a mode's extra attack (Flurry, Rapid Shot) and an effect's extra
//!    attacks, at the same bonus;
//! 3. the off hand's attack.
//!
//! The base attack bonus adds accuracy only: there are no iterative attacks.
//! Each attack is one resolution of
//! [`super::resolve::resolve`] with its own `AttackResolved`. They all ride
//! on the round's one attack clip: a melee clip's `hit` events in order,
//! then spread over the rest of the round ([`spread_hits`]); a ranged
//! clip's discharge profile, one distinct shot per roll,
//! and no more rolls than shots ([`capped_attacks`]).
//!
//! # Provisional, unverified
//!
//! KotOR II changes some of the numbers and adds feats: they come from
//! [`cotoroid_resources::CombatTraits`] (amendment 39).
//!
//! The content gives the base attack bonus per class level (`cls_atk_*`
//! `bab`), the feat chains (`feat.2da` `successor`) and the weapon sizes
//! and wields (`baseitems.2da`). The attack counts, the
//! two-weapon table, the share of Strength per hand, the mode
//! numbers and the ranged capacity come from the research.
//! Initiative and the spread of melee attacks over the
//! round are unknown to the research and stay Cotoroid's choices.
//!
//! Nothing here names a module, tag or resref of the game, reads a clock or
//! iterates a hash container.

use crate::combat::dice::{StreamDomain, stream_key};
use cotoroid_protocol::{AttackMode, EntityId, EntityKind, Modifier, ModifierSource};
use cotoroid_resources::CombatTraits;
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::SeedableRng;
use serde::{Deserialize, Serialize};

use super::weapon::WeaponProfile;
use super::{DEFAULT_HIT_TICK, ROUND_TICKS};
use crate::world::World;

/// The seeded stream the initiative draws come from (movement 0, scripts 1,
/// combat dice 2, attack variants 3). Each draw is a pure function of the
/// world's seed, the two fighters and their rounds so far (ADR-0051), so it
/// needs no saved position.
///
/// **Cotoroid's choice**: the research leaves initiative unknown and
/// confirms neither a d20 plus Dexterity contest nor handle order.
pub const INITIATIVE_STREAM: u64 = 4;

/// The mode of `round` when its first attack, landing, asks the target for a
/// save: the stun of Critical Strike and Sniper Shot, and, when `knocks`
/// ([`World::power_mode_knocks`]), the knockdown of Power Attack and Power
/// Blast. Else `None`.
pub(crate) fn strike_mode(round: &super::RoundState, knocks: bool) -> Option<AttackMode> {
    round.mode.map(|m| m.mode).filter(|m| match m {
        AttackMode::CriticalStrike | AttackMode::SniperShot => true,
        AttackMode::PowerAttack | AttackMode::PowerBlast => knocks,
        _ => false,
    })
}

/// (provisional) The nominal length of a mode stun: six
/// seconds at 60 ticks to the second.
pub const MODE_STUN_TICKS: u64 = 6 * 60;

/// (provisional) The nominal length of a power mode's knockdown: a tenth of
/// a second, as a push of the script language lasts.
pub const POWER_KNOCKDOWN_TICKS: u64 = 6;

/// The numbers of one mode at one rank (provisional).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ModeValues {
    /// Extra main-hand attacks in the round.
    pub extra_attacks: u32,
    /// Added to every attack of the round.
    pub attack: i32,
    /// Added to every damage roll of the round.
    pub damage: i32,
    /// Added to the user's own defence until its round ends.
    pub defence: i32,
    /// The weapon's threat range is multiplied by this (1: unchanged).
    pub threat_factor: i32,
    /// Added to the weapon's critical multiplier.
    pub multiplier: u32,
}

/// The numbers of `mode` at `rank` (1 to 3; others are clamped) in the game of
/// `traits`. KotOR I's, with KotOR II's after a slash where they differ:
///
/// | Mode | Rank 1, 2, 3 |
/// |---|---|
/// | Flurry | +1 attack; attack -4, -2, -1 / 0; defence -4, -2, -1 / -2, -1, 0 |
/// | Rapid Shot | +1 attack; attack and defence -4, -2, -1 |
/// | Power Attack, Power Blast | attack -3; damage +5, +8, +10 / +3, +7, +12 and critical multiplier +1 |
/// | Critical Strike, Sniper Shot | threat range x2, x3, x4; defence -5 |
#[must_use]
pub fn mode_values(traits: &CombatTraits, mode: AttackMode, rank: u8) -> ModeValues {
    let r = usize::from(rank.clamp(1, 3) - 1);
    match mode {
        AttackMode::Flurry => ModeValues {
            extra_attacks: 1,
            attack: traits.flurry_attack[r],
            defence: traits.flurry_defence[r],
            threat_factor: 1,
            ..ModeValues::default()
        },
        AttackMode::RapidShot => ModeValues {
            extra_attacks: 1,
            attack: [-4, -2, -1][r],
            defence: [-4, -2, -1][r],
            threat_factor: 1,
            ..ModeValues::default()
        },
        AttackMode::CriticalStrike | AttackMode::SniperShot => ModeValues {
            defence: -5,
            threat_factor: [2, 3, 4][r],
            ..ModeValues::default()
        },
        // `AttackMode` is non-exhaustive: Power Attack, Power Blast and any
        // later mode take the damage trade.
        _ => ModeValues {
            attack: -3,
            damage: traits.power_damage[r],
            multiplier: traits.power_multiplier,
            threat_factor: 1,
            ..ModeValues::default()
        },
    }
}

/// The first feat of each mode's chain, by its `nwscript.nss` constant, and
/// the whole chain the shipped `feat.2da` gives (`successor`; the value used
/// when the tables do not reach a rank).
pub const MODE_FEATS: [(AttackMode, &str, [i32; 3]); 6] = [
    (AttackMode::Flurry, "FEAT_FLURRY", [11, 91, 53]),
    (AttackMode::RapidShot, "FEAT_RAPID_SHOT", [30, 92, 26]),
    (AttackMode::PowerAttack, "FEAT_POWER_ATTACK", [28, 17, 83]),
    (
        AttackMode::CriticalStrike,
        "FEAT_CRITICAL_STRIKE",
        [8, 19, 81],
    ),
    (AttackMode::SniperShot, "FEAT_SNIPER_SHOT", [31, 20, 77]),
    (AttackMode::PowerBlast, "FEAT_POWER_BLAST", [29, 18, 82]),
];

/// The two-weapon chain: `feat.2da` row 3 and its successors (the K1
/// `nwscript.nss` names row 3 `FEAT_AMBIDEXTERITY`).
pub const TWO_WEAPON_FEATS: (&str, [i32; 3]) = ("FEAT_AMBIDEXTERITY", [3, 9, 85]);

/// The main hand's penalty with a second weapon, by two-weapon rank 0 to 3
/// (provisional).
pub const MAIN_HAND_PENALTY: [i32; 4] = [6, 6, 4, 2];

/// The off hand's penalty, by two-weapon rank 0 to 3 (provisional). Nothing eases it.
pub const OFF_HAND_PENALTY: [i32; 4] = [10, 6, 4, 2];

/// A light off-hand weapon or a double weapon eases the main hand's
/// penalty, and only the main hand's, by this.
pub const TWO_WEAPON_EASE: i32 = 2;

/// The Superior Two-Weapon Fighting chain
/// ([`CombatTraits::superior_two_weapon`]).
pub const SUPERIOR_TWO_WEAPON_FEATS: (&str, [i32; 3]) =
    ("FEAT_SUPERIOR_WEAPON_FOCUS_TWO_WEAPON_1", [159, 160, 161]);

/// What it adds to the main hand's and the off hand's attacks, by rank 0 to 3.
pub const SUPERIOR_TWO_WEAPON_BONUS: [(i32, i32); 4] = [(0, 0), (1, 0), (2, 0), (2, 1)];

/// The powers that help the party's attacks while they are only known
/// ([`CombatTraits::standing_attack_powers`]): name, row and points.
const INSPIRE_FOLLOWERS_STANDING: [(&str, i32, i32); 2] = [
    ("FORCE_POWER_INSPIRE_FOLLOWERS_III", 169, 1),
    ("FORCE_POWER_INSPIRE_FOLLOWERS_VI", 172, 2),
];
/// The same for the attacks on the party, as points taken off.
const CRUSH_OPPOSITION_STANDING: [(&str, i32, i32); 2] = [
    ("FORCE_POWER_CRUSH_OPPOSITION_III", 146, 1),
    ("FORCE_POWER_CRUSH_OPPOSITION_VI", 149, 2),
];

/// The dual strike chain ([`CombatTraits::team_and_targeting_feats`]): each
/// rank adds 2 to hit an enemy another party member attacks.
pub const DUAL_STRIKE_FEATS: (&str, [i32; 3]) = ("FEAT_DUAL_STRIKE", [190, 191, 192]);

/// The targeting feats, lowest tier first: a ranged attack gains 1 per tier,
/// the highest tier held alone. `successor` does not join the whole chain, so
/// each tier is found by its own name.
pub const TARGETING_FEATS: [(&str, i32); 8] = [
    ("FEAT_TARGETING_1", 126),
    ("FEAT_TARGETING_2", 127),
    ("FEAT_TARGETING_3", 128),
    ("FEAT_TARGETING_4", 129),
    ("FEAT_TARGETING_5", 130),
    ("FEAT_TARGETING_6", 131),
    ("FEAT_TARGETING_7", 132),
    ("FEAT_TARGETING_8", 133),
];

/// Close Combat and its improved form ([`CombatTraits::close_combat_feats`]).
pub const CLOSE_COMBAT_FEATS: [(&str, i32); 2] = [
    ("FEAT_CLOSE_COMBAT", 139),
    ("FEAT_IMPROVED_CLOSE_COMBAT", 140),
];

/// The tiers of Unarmed Specialist, lowest first (`feat.2da` rows;
/// [`CombatTraits::unarmed_feats`]): a four-sided die per tier.
pub const UNARMED_SPECIALIST_FEATS: [i32; 8] = [212, 213, 214, 215, 216, 217, 218, 219];

/// The tiers of Echani Strike: a four-sided die per tier beside those. Rows,
/// because the installed table gives the second the constant of the third.
pub const ECHANI_STRIKE_FEATS: [i32; 3] = [209, 210, 211];

/// The chance of Echani Strike's knockdown by tier 0 to 3, per cent.
pub const ECHANI_STRIKE_CHANCE: [u32; 4] = [0, 10, 15, 20];

/// What the save against that knockdown adds to the attacker's total level.
pub const ECHANI_STRIKE_DC: i32 = 15;

/// The faces of the dice both chains add.
const UNARMED_FEAT_DIE: u32 = 4;

/// A ranged attack no further than this from its target, centre to centre, is
/// made at close range ([`CombatTraits::close_ranged_attack`]).
pub const CLOSE_RANGE_MM: i64 = 5_000;

/// How a melee weapon is held, for the Strength its damage takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Grip {
    /// The main hand, or bare hands.
    Main,
    /// A two-handed or double weapon with nothing else in the off hand.
    Both,
    /// The off hand, the other end of a double weapon included.
    Off,
}

/// The Strength modifier `value` as the damage of a melee hit takes it: half
/// of a positive one in the off hand, one and a half times it with both hands,
/// the fraction dropped; a penalty whole.
const fn strength_by_grip(value: i32, grip: Grip) -> i32 {
    match grip {
        Grip::Off if value > 0 => value / 2,
        Grip::Both if value > 0 => value.saturating_mul(3) / 2,
        _ => value,
    }
}

/// The creature size a wielder without one is taken to be
/// (`CREATURE_SIZE_MEDIUM`, a `weaponsize` of the same scale).
pub const DEFAULT_CREATURE_SIZE: u32 = 3;

/// An attack mode in use: the mode, its rank and the feat that gave it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModeUse {
    /// The mode.
    pub mode: AttackMode,
    /// Its rank, 1 to 3.
    pub rank: u8,
    /// The feat (`GetLastCombatFeatUsed`).
    pub feat: i32,
}

impl ModeUse {
    /// The mode's numbers at its rank in the game of `traits`.
    #[must_use]
    pub fn values(&self, traits: &CombatTraits) -> ModeValues {
        mode_values(traits, self.mode, self.rank)
    }

    /// A stable name for counters.
    #[must_use]
    pub fn name(&self) -> String {
        format!("{:?}{}", self.mode, self.rank).to_ascii_lowercase()
    }
}

/// The off hand of a creature that fights with two.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OffHand {
    /// The off-hand weapon (the double weapon itself for its other end).
    pub profile: WeaponProfile,
    /// A light off-hand weapon (its `weaponsize` below the wielder's
    /// creature size) or the other end of a double weapon: the main-hand
    /// penalty eases by [`TWO_WEAPON_EASE`].
    pub light: bool,
}

/// One attack of a round, before it is rolled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttackSpec {
    /// The off hand's attack.
    pub off_hand: bool,
    /// The weapon it rolls with (a mode may have widened the threat).
    pub weapon: WeaponProfile,
    /// Its attack bonus modifiers.
    pub bonus: Vec<Modifier>,
    /// Its damage modifiers.
    pub damage: Vec<Modifier>,
    /// (81) The dice its weapon's properties add to the damage of a hit.
    pub extra: Vec<super::resolve::ExtraDamage>,
    /// The typed bonuses its weapon adds (`DAMAGE_BONUS`,
    /// massive criticals).
    pub bonus_damage: Vec<super::resolve::BonusDamage>,
}

/// What a round is rolled from (see [`World::attack_inputs`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttackInputs {
    /// The round's attacks, in resolution order.
    pub specs: Vec<AttackSpec>,
    /// The target's defence modifiers.
    pub defence: Vec<Modifier>,
    /// The effects on the attack.
    pub fx: crate::effects::rules::AttackEffects,
    /// How many of the two derived views were incomplete (a counter).
    pub incomplete: u64,
}

/// The hit offsets (ticks into the round) of `n` attacks riding on a clip
/// whose `hit` events are at `hits`: the events in order, then the attacks
/// left over spread evenly over the rest of the round after the last event
/// (**provisional**). No event: the first attack at
/// [`DEFAULT_HIT_TICK`]. Every offset is below [`ROUND_TICKS`].
#[must_use]
pub fn spread_hits(hits: &[u64], n: usize) -> Vec<u64> {
    let last_tick = ROUND_TICKS - 1;
    let mut events: Vec<u64> = hits.iter().map(|h| (*h).min(last_tick)).collect();
    if events.is_empty() {
        events.push(DEFAULT_HIT_TICK);
    }
    let mut out: Vec<u64> = events.iter().copied().take(n).collect();
    let last = out.last().copied().unwrap_or(DEFAULT_HIT_TICK);
    let extra = u64::try_from(n.saturating_sub(out.len())).unwrap_or(0);
    for j in 1..=extra {
        out.push(last + (last_tick - last) * j / (extra + 1));
    }
    out
}

/// How many of `admitted` attacks a ranged round resolves when its clip
/// fires a discharge profile of `shots` shots: at most one roll per shot,
/// the first ones in resolution order, so the main hand
/// before the off hand. No profile (`None`): all of them.
#[must_use]
pub fn capped_attacks(admitted: usize, shots: Option<usize>) -> usize {
    shots.map_or(admitted, |s| admitted.min(s.max(1)))
}

fn push_nonzero(list: &mut Vec<Modifier>, source: ModifierSource, value: i32) {
    if value != 0 {
        list.push(Modifier { source, value });
    }
}

impl World {
    /// The three feats of a chain: the first is `nwscript.nss`'s `name`
    /// (else `fallback[0]`); each next one is the previous row's `successor`
    /// in `feat.2da`, else the fallback.
    pub(crate) fn feat_chain(&self, name: &str, fallback: [i32; 3]) -> [i32; 3] {
        let mut chain = fallback;
        chain[0] = self.script_constant(name, fallback[0]);
        for k in 1..3 {
            let next = u32::try_from(chain[k - 1])
                .ok()
                .and_then(|row| {
                    self.rules
                        .as_ref()?
                        .feats
                        .get(cotoroid_rules::FeatId(row))?
                        .successor
                })
                .and_then(|s| i32::try_from(s.0).ok());
            if let Some(next) = next {
                chain[k] = next;
            }
        }
        chain
    }

    /// The feat chain of `mode`.
    #[must_use]
    pub fn mode_feats(&self, mode: AttackMode) -> [i32; 3] {
        MODE_FEATS
            .iter()
            .find(|(m, _, _)| *m == mode)
            .map_or([-1; 3], |(_, name, chain)| self.feat_chain(name, *chain))
    }

    /// The highest rank of `mode` `creature` has, as a mode in use.
    #[must_use]
    pub fn mode_rank(&self, creature: EntityId, mode: AttackMode) -> Option<ModeUse> {
        let chain = self.mode_feats(mode);
        (0..3u8).rev().find_map(|k| {
            let feat = chain[usize::from(k)];
            self.has_feat(creature, feat).then_some(ModeUse {
                mode,
                rank: k + 1,
                feat,
            })
        })
    }

    /// The mode and rank a feat is (a talent used by a script), if it is one.
    #[must_use]
    pub fn mode_of_feat(&self, feat: i32) -> Option<ModeUse> {
        AttackMode::ALL.into_iter().find_map(|mode| {
            let chain = self.mode_feats(mode);
            (0..3u8)
                .find(|k| chain[usize::from(*k)] == feat)
                .map(|k| ModeUse {
                    mode,
                    rank: k + 1,
                    feat,
                })
        })
    }

    /// The two-weapon rank of `creature`: 0 to 3, the highest of the
    /// two-weapon chain it has.
    #[must_use]
    pub fn two_weapon_rank(&self, creature: EntityId) -> u8 {
        let (name, fallback) = TWO_WEAPON_FEATS;
        let chain = self.feat_chain(name, fallback);
        (0..3u8)
            .rev()
            .find(|k| self.has_feat(creature, chain[usize::from(*k)]))
            .map_or(0, |k| k + 1)
    }

    /// The attack-round numbers of this world's game.
    #[must_use]
    pub fn combat_traits(&self) -> &'static CombatTraits {
        &self.game.traits().combat
    }

    /// Lays the share of Strength that `grip` gives on the damage modifiers of
    /// a melee hit ([`CombatTraits::strength_follows_grip`]).
    pub(crate) fn grip_strength(&self, damage: &mut [Modifier], grip: Grip) {
        if !self.combat_traits().strength_follows_grip {
            return;
        }
        for m in damage {
            if m.source == ModifierSource::Strength {
                m.value = strength_by_grip(m.value, grip);
            }
        }
    }

    /// Whether `weapon` is a two-handed or double melee weapon (`weaponwield`
    /// 3, the same test [`World::off_hand`] makes).
    pub(crate) fn held_in_both_hands(&self, weapon: &WeaponProfile) -> bool {
        let cotoroid_protocol::WeaponSource::Item { base_item } = weapon.source else {
            return false;
        };
        !weapon.ranged
            && self
                .rules
                .as_ref()
                .and_then(|r| r.base_items.get(cotoroid_rules::BaseItemId(base_item)))
                .and_then(|r| r.weapon_wield)
                == Some(cotoroid_rules::WeaponWield::TwoHandedSword)
    }

    /// What the highest targeting feat `creature` holds adds to a ranged
    /// attack.
    fn targeting_bonus(&self, creature: EntityId) -> i32 {
        if !self.combat_traits().team_and_targeting_feats {
            return 0;
        }
        (1..)
            .zip(TARGETING_FEATS)
            .filter(|(_, (name, row))| self.has_feat(creature, self.script_constant(name, *row)))
            .map(|(tier, _)| tier)
            .max()
            .unwrap_or(0)
    }

    /// The main character's Charisma modifier as `creature`, another member
    /// of the party, adds it to its attack rolls: a negative one lowers them.
    /// A main character who is set aside while a companion plays gives
    /// nothing.
    fn leadership_bonus(&self, creature: EntityId) -> i32 {
        if !self.combat_traits().charisma_leads_party
            || !self.control.in_party(creature)
            || self.main_character_aside()
        {
            return 0;
        }
        self.player()
            .filter(|p| *p != creature)
            .and_then(|p| self.derived(p))
            .map_or(0, |d| d.values.modifiers.cha)
    }

    /// Adds what the party and the targeting feats give `attacker`'s attack
    /// rolls, whoever the target is.
    pub(super) fn push_standing_bonuses(
        &self,
        attacker: EntityId,
        ranged: bool,
        bonus: &mut Vec<Modifier>,
    ) {
        if ranged {
            push_nonzero(bonus, ModifierSource::Feat, self.targeting_bonus(attacker));
        }
        push_nonzero(
            bonus,
            ModifierSource::Effect,
            self.leadership_bonus(attacker),
        );
    }

    /// How many of the Close Combat feats `creature` holds.
    fn close_combat_rank(&self, creature: EntityId) -> i32 {
        if !self.combat_traits().close_combat_feats {
            return 0;
        }
        CLOSE_COMBAT_FEATS
            .iter()
            .map(|(name, row)| i32::from(self.has_feat(creature, self.script_constant(name, *row))))
            .sum()
    }

    /// Adds what `target` and the distance to it give each attack in `specs`,
    /// by the weapon of that attack: the bonus of melee against a ranged
    /// weapon, that of a shot at close range, and the dual strike feats.
    pub(super) fn push_target_bonuses(
        &self,
        attacker: EntityId,
        target: EntityId,
        specs: &mut [AttackSpec],
    ) {
        let traits = self.combat_traits();
        let creature = self
            .entities
            .get(&target)
            .is_some_and(|e| e.kind == EntityKind::Creature);
        if creature {
            let melee = if self.weapon_profile(target).ranged {
                (traits.melee_on_ranged_attack - 2 * self.close_combat_rank(target)).max(0)
            } else {
                0
            };
            let close = if self.within_close_range(attacker, target) {
                traits.close_ranged_attack + self.close_combat_rank(attacker)
            } else {
                0
            };
            for spec in specs.iter_mut() {
                let value = if spec.weapon.ranged { close } else { melee };
                push_nonzero(&mut spec.bonus, ModifierSource::Effect, value);
            }
        }
        self.push_dual_strike(attacker, target, specs);
        self.push_standing_powers(attacker, target, specs);
    }

    /// Whether `a` and `b` are no more than [`CLOSE_RANGE_MM`] apart, height
    /// included.
    fn within_close_range(&self, a: EntityId, b: EntityId) -> bool {
        let at = |id| self.entities.get(&id).map(|e| e.position);
        at(a).zip(at(b)).is_some_and(|(a, b)| {
            let d2: i128 = [a.x_mm - b.x_mm, a.y_mm - b.y_mm, a.z_mm - b.z_mm]
                .iter()
                .map(|d| i128::from(*d) * i128::from(*d))
                .sum();
            d2 <= i128::from(CLOSE_RANGE_MM) * i128::from(CLOSE_RANGE_MM)
        })
    }

    /// What knowing Inspire Followers and Crush Opposition changes without a
    /// cast: a light member of the party gives each attack of the party 1 with
    /// the third tier and 2 with the sixth, and a dark one takes as much off
    /// the main hand's attacks on the party. Only the best counts.
    fn push_standing_powers(&self, attacker: EntityId, target: EntityId, specs: &mut [AttackSpec]) {
        if !self.combat_traits().standing_attack_powers {
            return;
        }
        let best = |powers: [(&str, i32, i32); 2], fits: fn(i32) -> bool| {
            self.control
                .party()
                .iter()
                .filter(|m| self.sheet(**m).is_some_and(|s| fits(s.good_evil)))
                .flat_map(|m| {
                    powers.iter().filter_map(|(name, row, value)| {
                        self.knows_power(*m, self.script_constant(name, *row))
                            .then_some(*value)
                    })
                })
                .max()
                .unwrap_or(0)
        };
        if self.control.in_party(attacker) {
            let value = best(INSPIRE_FOLLOWERS_STANDING, |good_evil| good_evil >= 60);
            for spec in specs {
                push_nonzero(&mut spec.bonus, ModifierSource::Effect, value);
            }
        } else if self.control.in_party(target) {
            let value = best(CRUSH_OPPOSITION_STANDING, |good_evil| good_evil <= 40);
            for spec in specs.iter_mut().filter(|s| !s.off_hand) {
                push_nonzero(&mut spec.bonus, ModifierSource::Effect, -value);
            }
        }
    }

    /// The dual strike feats: 2 per rank on every attack of a party member
    /// against an enemy that another member attacks, or attacked last,
    /// however long ago.
    fn push_dual_strike(&self, attacker: EntityId, target: EntityId, specs: &mut [AttackSpec]) {
        if !self.combat_traits().team_and_targeting_feats || !self.control.in_party(attacker) {
            return;
        }
        let (name, rows) = DUAL_STRIKE_FEATS;
        let rank = self.chain_rank(attacker, name, rows);
        if rank == 0
            || !self.control.party().iter().any(|m| {
                *m != attacker
                    && (self.attempted_attack_target(*m) == Some(target)
                        || self.combatant(*m).and_then(|c| c.last_target) == Some(target))
            })
        {
            return;
        }
        for spec in specs {
            push_nonzero(&mut spec.bonus, ModifierSource::Feat, 2 * rank);
        }
    }

    /// Whether `mode` can be used with `creature`'s weapon now.
    #[must_use]
    pub fn mode_fits_weapon(&self, creature: EntityId, mode: AttackMode) -> bool {
        self.weapon_profile(creature).ranged == mode.ranged()
    }

    /// The off hand of `creature`: an item in the left weapon slot that is a
    /// weapon, or the other end of a double weapon (`weaponwield` 3) in the
    /// main hand; a test may install one. A simple creature has none.
    #[must_use]
    pub fn off_hand(&self, creature: EntityId) -> Option<OffHand> {
        if let Some(o) = self.combat.test_off_hands.get(&creature) {
            return Some(*o);
        }
        let held = self
            .items
            .store
            .equipped(creature, crate::items::slots::RIGHT_WEAPON);
        self.off_hand_beside(creature, held)
    }

    /// [`World::off_hand`] as it would be with `main` in `creature`'s main
    /// hand: a weapon that uses both hands would empty the left one,
    /// and a double weapon brings its own other end.
    pub(crate) fn off_hand_beside(
        &self,
        creature: EntityId,
        main: Option<crate::items::ItemId>,
    ) -> Option<OffHand> {
        let kind = self.entities.get(&creature)?.kind;
        if !matches!(kind, EntityKind::Creature | EntityKind::Player)
            || self.is_simple_creature(creature)
        {
            return None;
        }
        let rules = self.rules.as_ref()?;
        let held = self
            .items
            .store
            .equipped(creature, crate::items::slots::RIGHT_WEAPON);
        let row_of = |id: crate::items::ItemId| {
            let base_item = u32::try_from(self.item(id)?.base_item).ok()?;
            let row = rules
                .base_items
                .get(cotoroid_rules::BaseItemId(base_item))?;
            Some((base_item, row))
        };
        let main_wield = main.and_then(row_of).and_then(|(_, r)| r.weapon_wield);
        let left = self
            .items
            .store
            .equipped(creature, crate::items::slots::LEFT_WEAPON)
            .filter(|_| main == held || !main.is_some_and(|m| self.item_uses_both_hands(m)));
        if let Some((base_item, row)) = left.and_then(row_of) {
            let profile = WeaponProfile::from_base_item(
                row,
                cotoroid_protocol::WeaponSource::Item { base_item },
            )?;
            let light = self.light_for(creature, row);
            return Some(OffHand { profile, light });
        }
        if main_wield == Some(cotoroid_rules::WeaponWield::TwoHandedSword) {
            let profile = if main == held {
                self.weapon_profile(creature)
            } else {
                self.item_weapon_profile(main?)?
            };
            return Some(OffHand {
                profile,
                light: true,
            });
        }
        None
    }

    /// Whether a weapon of `row` is light in `creature`'s off hand: its
    /// `weaponsize` is below the wielder's creature size.
    fn light_for(&self, creature: EntityId, row: &cotoroid_rules::BaseItemRow) -> bool {
        let size = self.creature_size(creature);
        row.weapon_size
            .is_some_and(|s| u32::try_from(s.raw()).is_ok_and(|w| w < size))
    }

    /// For the item screens: `None` when `item` cannot go in an off-hand
    /// slot, otherwise whether it would be a light off-hand weapon for
    /// `creature` (the main hand's penalty then eases by
    /// [`TWO_WEAPON_EASE`]), by the rule [`World::off_hand`] uses.
    #[must_use]
    pub fn item_light_off_hand(
        &self,
        creature: EntityId,
        item: crate::items::ItemId,
    ) -> Option<bool> {
        let table_row = self.base_item_of(item)?;
        if !table_row.allows(crate::items::slots::LEFT_WEAPON) {
            return None;
        }
        let base_item = u32::try_from(self.item(item)?.base_item).ok()?;
        let row = self
            .rules
            .as_ref()?
            .base_items
            .get(cotoroid_rules::BaseItemId(base_item))?;
        Some(self.light_for(creature, row))
    }

    /// The creature size of `creature` (`appearance.2da` `sizecategory`, on
    /// the `weaponsize` scale), [`DEFAULT_CREATURE_SIZE`] without one.
    fn creature_size(&self, creature: EntityId) -> u32 {
        self.sheet(creature)
            .and_then(|s| cotoroid_rules::AppearanceId::from_cell(s.appearance))
            .and_then(|id| self.rules.as_ref()?.appearances.get(id))
            .and_then(|row| row.size_category)
            .and_then(|s| u32::try_from(s.index()).ok())
            .filter(|s| *s > 0)
            .unwrap_or(DEFAULT_CREATURE_SIZE)
    }

    /// Installs an off hand for `creature` (tests; content never reaches it).
    #[doc(hidden)]
    pub fn set_test_off_hand(&mut self, creature: EntityId, off_hand: OffHand) {
        self.combat.test_off_hands.insert(creature, off_hand);
    }

    /// The attacks of `attacker`'s round with `weapon` and `mode`, in
    /// resolution order (see the module docs). `bonus` and `damage` are the
    /// round's ordinary modifiers ([`World::attack_modifiers`]).
    pub(crate) fn plan_attacks(
        &self,
        attacker: EntityId,
        weapon: &WeaponProfile,
        mode: Option<ModeUse>,
        bonus: &[Modifier],
        damage: &[Modifier],
    ) -> Vec<AttackSpec> {
        self.plan_attacks_beside(
            attacker,
            weapon,
            self.off_hand(attacker),
            mode,
            bonus,
            damage,
        )
    }

    /// [`World::plan_attacks`] with the off hand given (the item screens judge
    /// a weapon with the off hand it would have).
    pub(crate) fn plan_attacks_beside(
        &self,
        attacker: EntityId,
        weapon: &WeaponProfile,
        off: Option<OffHand>,
        mode: Option<ModeUse>,
        bonus: &[Modifier],
        damage: &[Modifier],
    ) -> Vec<AttackSpec> {
        let traits = self.combat_traits();
        let values = mode.map(|m| m.values(traits)).unwrap_or_default();
        let rank = usize::from(self.two_weapon_rank(attacker).min(3));
        let superior = if traits.superior_two_weapon && off.is_some() {
            let (name, rows) = SUPERIOR_TWO_WEAPON_FEATS;
            usize::try_from(self.chain_rank(attacker, name, rows)).unwrap_or(0)
        } else {
            0
        };
        let (superior_main, superior_off) = SUPERIOR_TWO_WEAPON_BONUS[superior.min(3)];
        let main_penalty = off.map_or(0, |o| {
            superior_main
                - (MAIN_HAND_PENALTY[rank] - if o.light { TWO_WEAPON_EASE } else { 0 }).max(0)
        });
        // Both hands are on the weapon when the off hand is empty or is its
        // own other end.
        let main_grip = if self.held_in_both_hands(weapon)
            && off.is_none_or(|o| o.profile.source == weapon.source)
        {
            Grip::Both
        } else {
            Grip::Main
        };
        // Keen adds one base width to the threat width: a
        // weapon of width w threatens over 2w with keen alone and over 3w, 4w
        // and 5w with keen and the basic, improved and master mode (a mode
        // alone gives 2w, 3w and 4w). It changes neither the multiplier nor the
        // confirmation. A mode's own addition to the multiplier is laid here,
        // under what a form adds later.
        let keen_of = |off_hand: bool| {
            self.hand_item(attacker, off_hand)
                .is_some_and(|item| self.is_keen(item))
        };
        let base_factor = self
            .sheet(attacker)
            .and_then(crate::creature::CreatureSheet::active_balance)
            .and_then(|b| u32::try_from(b.damage_factor).ok())
            .unwrap_or(1)
            .max(1);
        let widen = |w: &WeaponProfile, keen: bool| {
            let mut w = *w;
            w.base_factor = base_factor;
            if values.multiplier > 0 {
                w.multiplier = w.multiplier.max(1).saturating_add(values.multiplier);
            }
            let factor = values.threat_factor.max(1) + i32::from(keen);
            if factor > 1 {
                w.threat = w.threat.clamp(1, 20).saturating_mul(factor).min(20);
            }
            w
        };
        let bare_hands = self.unarmed_feat_dice(attacker, weapon);
        let main_spec = || {
            let mut b = bonus.to_vec();
            push_nonzero(&mut b, ModifierSource::TwoWeapon, main_penalty);
            push_nonzero(&mut b, ModifierSource::AttackMode, values.attack);
            let mut d = damage.to_vec();
            self.grip_strength(&mut d, main_grip);
            push_nonzero(&mut d, ModifierSource::AttackMode, values.damage);
            AttackSpec {
                off_hand: false,
                weapon: widen(weapon, keen_of(false)),
                bonus: b,
                damage: d,
                extra: bare_hands.clone(),
                bonus_damage: Vec::new(),
            }
        };
        let mut out = vec![main_spec()];
        // haste and `EffectModifyAttacks` add attacks (the only
        // line of this file the effects touch). The game may limit how many
        // they give; a mode's own and Juyo's are outside that limit (the
        // latter **provisional**).
        let from_effects = self
            .effect_extra_attacks(attacker)
            .min(traits.effect_attack_limit.unwrap_or(u32::MAX));
        for _ in 0..values.extra_attacks.saturating_add(from_effects) {
            out.push(main_spec());
        }
        if let Some(o) = off {
            let penalty = superior_off - OFF_HAND_PENALTY[rank];
            let mut b = bonus.to_vec();
            if o.profile.ranged != weapon.ranged {
                // The off hand's own kind decides the ability to hit.
                for m in &mut b {
                    if matches!(
                        m.source,
                        ModifierSource::Strength | ModifierSource::Dexterity
                    ) {
                        *m = self.ability_for(attacker, o.profile.ranged);
                    }
                }
                // And whether the targeting feats count.
                let targeting = self.targeting_bonus(attacker);
                push_nonzero(
                    &mut b,
                    ModifierSource::Feat,
                    if o.profile.ranged {
                        targeting
                    } else {
                        -targeting
                    },
                );
            }
            push_nonzero(&mut b, ModifierSource::TwoWeapon, penalty);
            push_nonzero(&mut b, ModifierSource::AttackMode, values.attack);
            // The off hand's damage takes the Strength modifier in melee, by
            // its grip, and none with a blaster.
            let mut d: Vec<Modifier> = damage
                .iter()
                .filter(|m| !(o.profile.ranged && m.source == ModifierSource::Strength))
                .copied()
                .collect();
            if !o.profile.ranged && weapon.ranged {
                d.insert(0, self.ability_for(attacker, false));
            }
            self.grip_strength(&mut d, Grip::Off);
            push_nonzero(&mut d, ModifierSource::AttackMode, values.damage);
            out.push(AttackSpec {
                off_hand: true,
                weapon: widen(&o.profile, keen_of(true)),
                bonus: b,
                damage: d,
                extra: Vec::new(),
                bonus_damage: Vec::new(),
            });
        }
        out
    }

    /// The highest tier of `chain` that `creature` holds, 0 with none.
    fn unarmed_tier(&self, creature: EntityId, chain: &[i32]) -> usize {
        if !self.combat_traits().unarmed_feats {
            return 0;
        }
        chain
            .iter()
            .rposition(|row| self.has_feat(creature, *row))
            .map_or(0, |k| k + 1)
    }

    /// The dice the unarmed feats add to a hit of `attacker` with `weapon`:
    /// none unless it is the bare hand. A critical hit multiplies them.
    fn unarmed_feat_dice(
        &self,
        attacker: EntityId,
        weapon: &WeaponProfile,
    ) -> Vec<super::resolve::ExtraDamage> {
        if weapon.source != cotoroid_protocol::WeaponSource::Unarmed {
            return Vec::new();
        }
        let tiers = self.unarmed_tier(attacker, &UNARMED_SPECIALIST_FEATS)
            + self.unarmed_tier(attacker, &ECHANI_STRIKE_FEATS);
        match u32::try_from(tiers) {
            Ok(count) if count > 0 => vec![super::resolve::ExtraDamage {
                count,
                sides: UNARMED_FEAT_DIE,
                critical_only: false,
            }],
            _ => Vec::new(),
        }
    }

    /// Echani Strike: the first attack of a round with bare hands has landed
    /// on `target`. At the tier's chance a creature that is not immune to
    /// knockdown makes a Fortitude save against [`ECHANI_STRIKE_DC`] plus the
    /// attacker's total level, and a failed save knocks it down for
    /// [`POWER_KNOCKDOWN_TICKS`]. Nothing is drawn for an attacker without the
    /// feat, and a later hit of a round whose first attack missed does not
    /// try.
    pub(crate) fn apply_echani_strike(&mut self, attacker: EntityId, target: EntityId) {
        let tier = self.unarmed_tier(attacker, &ECHANI_STRIKE_FEATS);
        if tier == 0
            || self.is_dead(target)
            || self.sheet(target).is_none()
            || self.weapon_profile(attacker).source != cotoroid_protocol::WeaponSource::Unarmed
        {
            return;
        }
        self.open_pair_die(super::dice::StreamDomain::OnHit, attacker, target);
        if self.combat.dice.roll(100) > ECHANI_STRIKE_CHANCE[tier.min(3)] {
            return;
        }
        let level = self.sheet(attacker).map_or(0, |s| s.effective_level());
        self.strike_save(
            attacker,
            target,
            crate::effects::StateKind::Pushed,
            POWER_KNOCKDOWN_TICKS,
            level.saturating_add(ECHANI_STRIKE_DC),
        );
    }

    /// The ability modifier of `creature` to hit with a ranged (Dexterity) or
    /// melee (Strength) weapon.
    fn ability_for(&self, creature: EntityId, ranged: bool) -> Modifier {
        let m = self
            .derived(creature)
            .map(|d| d.values.modifiers)
            .unwrap_or_default();
        if ranged {
            Modifier {
                source: ModifierSource::Dexterity,
                value: m.dex,
            }
        } else {
            Modifier {
                source: ModifierSource::Strength,
                value: m.str,
            }
        }
    }

    /// Whether the first attack of `attacker`'s round in progress was a
    /// (confirmed) critical hit in a game whose power modes then knock the
    /// target down. The result is the one the round recorded when it was
    /// rolled.
    pub(crate) fn power_mode_knocks(&self, attacker: EntityId) -> bool {
        self.combat_traits().power_knockdown
            && self
                .combatant(attacker)
                .is_some_and(|c| c.last_result == Some(super::AttackResultKind::Critical))
    }

    /// (provisional) The mode stun of a Critical Strike or
    /// Sniper Shot round: the first attack of the round has landed on
    /// `target` (a plain or critical hit; a critical need not be confirmed).
    /// A target immune to stun is not asked; otherwise it makes a Fortitude
    /// save against the attacker's total level plus Strength (Critical
    /// Strike) or Intelligence (Sniper Shot), with no added ten, and a
    /// failed save stuns it for six seconds. A target that is dead, or has no
    /// save (a door, a placeable), is skipped. The save is the ordinary one,
    /// so the event stream shows `SavingThrowRolled` and `EffectApplied`.
    ///
    /// A Power Attack or Power Blast whose first attack was a critical hit
    /// ([`strike_mode`]) asks in the same way for a knockdown instead: an
    /// immunity to knockdown stops it, the difficulty is the total level plus
    /// twice the Strength (Power Attack) or Dexterity (Power Blast) modifier,
    /// and a failed save pushes the target back as `EffectForcePushed` does,
    /// for [`POWER_KNOCKDOWN_TICKS`]. The counters are shared with the stun.
    pub(crate) fn apply_mode_strike(
        &mut self,
        attacker: EntityId,
        target: EntityId,
        mode: AttackMode,
    ) {
        use crate::effects::StateKind;
        if self.is_dead(target) {
            return;
        }
        let (state, ticks) = match mode {
            AttackMode::PowerAttack | AttackMode::PowerBlast => {
                (StateKind::Pushed, POWER_KNOCKDOWN_TICKS)
            }
            _ => (StateKind::Stunned, MODE_STUN_TICKS),
        };
        let Some(values) = self.derived(attacker).map(|d| d.values.modifiers) else {
            return;
        };
        let level = self.sheet(attacker).map_or(0, |s| s.effective_level());
        let ability = match mode {
            AttackMode::SniperShot => values.int,
            AttackMode::PowerAttack => values.str.saturating_mul(2),
            AttackMode::PowerBlast => values.dex.saturating_mul(2),
            _ => values.str,
        };
        self.strike_save(
            attacker,
            target,
            state,
            ticks,
            level.saturating_add(ability),
        );
    }

    /// Puts `state` on `target` for `ticks` unless it is immune or passes a
    /// Fortitude save against `dc` (a target with no save is skipped).
    fn strike_save(
        &mut self,
        attacker: EntityId,
        target: EntityId,
        state: crate::effects::StateKind,
        ticks: u64,
        dc: i32,
    ) {
        use crate::effects::EffectKind;
        use cotoroid_protocol::{EffectDuration, SaveKind, SaveResult};
        if self.blocked_by_immunity(target, &EffectKind::State(state)) {
            self.combat.stats.mode_stun_immune += 1;
            return;
        }
        let none = self.script_constant("SAVING_THROW_TYPE_NONE", 0);
        let Some(result) =
            self.saving_throw_plain(target, Some(attacker), SaveKind::Fortitude, dc, none)
        else {
            return;
        };
        if result != SaveResult::Failed {
            self.combat.stats.mode_stun_resisted += 1;
            return;
        }
        if self
            .test_apply_effect(
                target,
                EffectKind::State(state),
                EffectDuration::Temporary,
                ticks,
                Some(attacker),
            )
            .is_some()
        {
            self.combat.stats.mode_stun_applied += 1;
        }
    }

    /// The defence penalty of a mode `target` is fighting with now (its front
    /// attack's round in progress), as a modifier, if any.
    pub(crate) fn mode_defence(&self, target: EntityId) -> Option<Modifier> {
        let (_, a) = self.front_attack(target)?;
        let value = a.round.as_ref()?.mode?.values(self.combat_traits()).defence;
        (value != 0).then_some(Modifier {
            source: ModifierSource::AttackMode,
            value,
        })
    }

    /// The natural d20 of `entity`'s initiative against `opponent`: a pure
    /// draw on [`INITIATIVE_STREAM`] of the world's seed at a position given
    /// by the two fighters and the rounds they have had against each other,
    /// so both read the same faces, nothing needs saving, and no tick is in
    /// it (ADR-0051: the same fight some ticks later rolls the same). A test
    /// may force it.
    #[must_use]
    pub fn initiative_roll(&self, entity: EntityId, opponent: EntityId) -> u32 {
        if let Some(r) = self.combat.test_initiative.get(&entity) {
            return (*r).clamp(1, 20);
        }
        let mut rng = ChaCha8Rng::from_seed(self.combat.dice.seed());
        rng.set_stream(INITIATIVE_STREAM);
        let rounds = self.pair_rounds(entity, opponent) + self.pair_rounds(opponent, entity);
        let slot = stream_key(
            StreamDomain::Initiative,
            &[
                self.stream_identity(entity),
                self.stream_identity(opponent),
                rounds,
            ],
        );
        rng.set_word_pos(u128::from(slot >> 4) * 16);
        use cotoroid_rules::Dice;
        cotoroid_rules::SeededDice::from_generator(rng)
            .roll_die(20)
            .unwrap_or(1)
    }

    /// Adds feats to `entity`'s sheet (tests of the modes and the two-weapon
    /// chain; content gives feats through the templates and level-ups).
    #[doc(hidden)]
    pub fn grant_test_feats(&mut self, entity: EntityId, feats: &[i32]) {
        if let Some(sheet) = self.sheet_mut(entity) {
            for f in feats {
                if !sheet.progression.feats.contains(f) {
                    sheet.progression.feats.push(*f);
                }
            }
        }
    }

    /// Forces `entity`'s initiative d20 (tests; content never reaches it).
    #[doc(hidden)]
    pub fn set_test_initiative(&mut self, entity: EntityId, roll: u32) {
        self.combat.test_initiative.insert(entity, roll);
    }

    /// The Dexterity modifier initiative adds.
    pub(crate) fn initiative_modifier(&self, entity: EntityId) -> i32 {
        self.derived(entity).map_or(0, |d| d.values.modifiers.dex)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// no more rolls than shots, the first ones kept.
    #[test]
    fn a_discharge_profile_carries_at_most_one_roll_per_shot() {
        // Dual pistols, Power Blast (profile 4, one shot): main and off admitted.
        assert_eq!(capped_attacks(2, Some(1)), 1);
        // Profile 1 (four shots): both rolls; profile 2 (six): all three of Rapid Shot.
        assert_eq!(capped_attacks(2, Some(4)), 2);
        assert_eq!(capped_attacks(3, Some(6)), 3);
        // Profile 3 (two shots at the same moment) carries two.
        assert_eq!(capped_attacks(2, Some(2)), 2);
        // No profile: every admitted attack.
        assert_eq!(capped_attacks(3, None), 3);
        // A profile always carries the first attack.
        assert_eq!(capped_attacks(1, Some(0)), 1);
    }

    #[test]
    fn the_mode_values_are_pinned() {
        let k1 = &cotoroid_resources::GameId::K1.traits().combat;
        let f = mode_values(k1, AttackMode::Flurry, 1);
        assert_eq!((f.extra_attacks, f.attack, f.defence), (1, -4, -4));
        assert_eq!(mode_values(k1, AttackMode::Flurry, 3).attack, -1);
        // Rapid Shot costs defence as Flurry does.
        let r = mode_values(k1, AttackMode::RapidShot, 2);
        assert_eq!((r.extra_attacks, r.attack, r.defence), (1, -2, -2));
        assert_eq!(mode_values(k1, AttackMode::RapidShot, 3).defence, -1);
        for m in [AttackMode::PowerAttack, AttackMode::PowerBlast] {
            assert_eq!(mode_values(k1, m, 2).defence, 0);
        }
        for m in [AttackMode::PowerAttack, AttackMode::PowerBlast] {
            let d: Vec<i32> = (1..=3).map(|k| mode_values(k1, m, k).damage).collect();
            assert_eq!(d, vec![5, 8, 10]);
            assert_eq!(mode_values(k1, m, 1).attack, -3);
            assert_eq!(mode_values(k1, m, 1).extra_attacks, 0);
        }
        for m in [AttackMode::CriticalStrike, AttackMode::SniperShot] {
            let t: Vec<i32> = (1..=3)
                .map(|k| mode_values(k1, m, k).threat_factor)
                .collect();
            assert_eq!(t, vec![2, 3, 4]);
            assert_eq!(mode_values(k1, m, 1).defence, -5);
        }
        // Out-of-range ranks are clamped.
        assert_eq!(
            mode_values(k1, AttackMode::Flurry, 0),
            mode_values(k1, AttackMode::Flurry, 1)
        );
        assert_eq!(
            mode_values(k1, AttackMode::Flurry, 9),
            mode_values(k1, AttackMode::Flurry, 3)
        );
    }

    #[test]
    fn kotor_two_changes_flurry_and_the_power_modes_and_no_other() {
        use cotoroid_resources::GameId::{K1, K2};
        let (k1, k2) = (&K1.traits().combat, &K2.traits().combat);
        let of = |mode, f: fn(ModeValues) -> i32| {
            (1..=3)
                .map(|r| f(mode_values(k2, mode, r)))
                .collect::<Vec<i32>>()
        };
        assert_eq!(of(AttackMode::Flurry, |v| v.attack), [-4, -2, 0]);
        assert_eq!(of(AttackMode::Flurry, |v| v.defence), [-2, -1, 0]);
        assert_eq!(mode_values(k2, AttackMode::Flurry, 3).extra_attacks, 1);
        for m in [AttackMode::PowerAttack, AttackMode::PowerBlast] {
            assert_eq!(of(m, |v| v.damage), [3, 7, 12]);
            assert_eq!(of(m, |v| v.attack), [-3; 3]);
            assert!((1..=3).all(|r| mode_values(k2, m, r).multiplier == 1));
            assert_eq!(mode_values(k1, m, 3).multiplier, 0);
        }
        for m in [
            AttackMode::RapidShot,
            AttackMode::CriticalStrike,
            AttackMode::SniperShot,
        ] {
            for r in 1..=3 {
                assert_eq!(mode_values(k2, m, r), mode_values(k1, m, r), "{m:?}");
            }
        }
    }

    #[test]
    fn only_a_positive_strength_modifier_follows_the_grip() {
        for (value, off, both) in [(5, 2, 7), (4, 2, 6), (1, 0, 1), (0, 0, 0), (-3, -3, -3)] {
            assert_eq!(strength_by_grip(value, Grip::Off), off);
            assert_eq!(strength_by_grip(value, Grip::Both), both);
            assert_eq!(strength_by_grip(value, Grip::Main), value);
        }
    }

    #[test]
    fn extra_attacks_ride_on_the_hit_events_then_spread_over_the_round() {
        assert_eq!(spread_hits(&[48], 1), vec![48]);
        assert_eq!(spread_hits(&[], 1), vec![DEFAULT_HIT_TICK]);
        // Two hit events carry two attacks.
        assert_eq!(spread_hits(&[30, 60], 2), vec![30, 60]);
        assert_eq!(spread_hits(&[30, 60], 1), vec![30]);
        // One event, three attacks: 48, then 48 + 131/3, 48 + 2*131/3.
        assert_eq!(spread_hits(&[48], 3), vec![48, 91, 135]);
        // No event: from the default hit.
        assert_eq!(spread_hits(&[], 2), vec![90, 134]);
        // Never past the round.
        assert!(spread_hits(&[500], 4).iter().all(|h| *h < ROUND_TICKS));
    }

    /// A script's talent names a mode by its feat: each feat of a chain is
    /// that mode at its rank (the AI's `ActionUseTalentOnObject`).
    #[test]
    fn a_mode_feat_names_its_mode_and_rank() {
        let w = World::new(0);
        for (mode, _, chain) in MODE_FEATS {
            assert_eq!(w.mode_feats(mode), chain, "no tables: the shipped chain");
            for (k, feat) in chain.iter().enumerate() {
                let m = w.mode_of_feat(*feat).expect("a mode feat");
                assert_eq!((m.mode, usize::from(m.rank), m.feat), (mode, k + 1, *feat));
            }
        }
        // Feats that are not modes (two-weapon, a proficiency).
        for feat in [3, 9, 85, 39, -1] {
            assert_eq!(w.mode_of_feat(feat), None, "{feat}");
        }
        let six: std::collections::BTreeSet<i32> = MODE_FEATS
            .iter()
            .flat_map(|(_, _, c)| c.iter().copied())
            .collect();
        assert_eq!(six.len(), 18, "the chains do not share a feat");
    }

    #[test]
    fn the_two_weapon_tables_are_pinned() {
        assert_eq!(MAIN_HAND_PENALTY, [6, 6, 4, 2]);
        assert_eq!(OFF_HAND_PENALTY, [10, 6, 4, 2]);
        assert_eq!(TWO_WEAPON_EASE, 2);
        assert_eq!(DEFAULT_CREATURE_SIZE, 3);
        assert_eq!(TWO_WEAPON_FEATS.1, [3, 9, 85]);
    }
}
