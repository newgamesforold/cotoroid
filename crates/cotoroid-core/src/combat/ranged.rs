// SPDX-License-Identifier: GPL-3.0-or-later

//! The shots of a ranged attack (ADR-0022 amendment 11).
//!
//! A blaster attack fires a **discharge profile**: a fixed number of shots
//! at fixed offsets from the start of the attack. The
//! profile depends on the weapon family and the attack clip; the attack's
//! one roll rides on one of the shots, chosen with equal chance, and
//! the other shots are decorative misses that roll nothing. A hit's damage
//! lands when that shot's bolt arrives: the shot's offset plus the flight
//! over the distance at the round's start at 42 m/s.
//!
//! **Which profile.** The research names neutral families P, Q, R and H;
//! P is the pistol family, Q the two pistols, R the rifle family and H the
//! repeating blasters. Cotoroid maps them to the blaster
//! clip families `b5` (one pistol), `b6` (two pistols, the only other
//! two-hand-free blaster family), `b7` (rifle) and `b9` (heavy), and the
//! profile number to the clip variant `a1`..`a4` (the ordinary shot, then
//! the Rapid Shot, Sniper Shot and Power Blast clips). Both mappings are
//! unconfirmed. A clip with no profile
//! (a clip that is not a blaster clip, with no wield profile) falls back to
//! one shot at [`super::RANGED_FIRE_TICK`]. An actor of **appearance
//! category 3** (the HK-47 archetype) uses the complete alternate
//! table `3-P1`..`3-H4`; a **non-humanoid** (small or large posture) actor
//! uses its appearance's own table, whatever it wields. Profiles
//! with alternating emitters carry a per-shot hand mask.
//!
//! **Delivery.** Once a shot has left the barrel its damage is a
//! scheduler job, not part of the shooter's round: the shooter's death or an
//! interrupted attack no longer cancels it. A target dead or gone when it
//! arrives takes nothing.
//!
//! **A bolt sent back** (result deflected, ADR-0022 amendment 42). It leaves
//! the barrel like any other ([`DeflectedBolt`]), meets the defender, whose
//! protections cut the damage without being used up, and arrives at its
//! shooter one more flight later. It always hits and is never sent back again.
//!
//! Nothing here names a module, tag or resref of the game.

use cotoroid_protocol::{EntityId, Position};

use crate::script::{Action, Job};

use super::{BOLT_FLIGHT_TICKS, BOLT_SPEED_MM_PER_TICK, RANGED_FIRE_TICK, ROUND_TICKS};
use crate::world::World;

/// The shots of one ranged attack, as offsets from its start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shots {
    /// When each shot leaves the barrel, in order.
    pub offsets: Vec<u64>,
    /// The index of the shot that carries the attack's roll.
    pub roll: u32,
    /// When that shot's bolt arrives: the damage of a hit lands then.
    pub hit_offset: u64,
    /// The hand of each shot in `offsets` (`true` the off hand);
    /// empty when the profile has no hand mask.
    pub shot_hands: Vec<bool>,
}

/// The shots of a ranged round that carries several rolls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Volley {
    /// When each shot leaves the barrel, in order.
    pub offsets: Vec<u64>,
    /// For each roll, in roll order, the index of the shot that carries it.
    pub rolls: Vec<u32>,
    /// For each roll, when its bolt arrives.
    pub hit_offsets: Vec<u64>,
    /// For each roll, the hand of the shot that carries it:
    /// `Some(true)` the off hand, `None` when the profile has no hand mask.
    pub hands: Vec<Option<bool>>,
    /// The hand of every shot in `offsets` (`true` the off hand), the
    /// same mask the damage side reads; empty when the profile has no mask.
    pub shot_hands: Vec<bool>,
}

/// A bolt the defender sends back, until it meets the defender.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DeflectedBolt {
    /// The shooter.
    pub actor: EntityId,
    /// The attack action.
    pub action: cotoroid_protocol::ActionId,
    /// The round it is fired in; `None` once it has left the barrel, when it
    /// no longer depends on that round.
    pub round: Option<u32>,
    /// The defender.
    pub target: EntityId,
    /// The hit it would have been: each part's amount and damage type, the
    /// weapon's own type first. Once it has left the barrel, the one part the
    /// defender's protections left.
    pub parts: Vec<(i32, i32)>,
    /// Fired by the off hand.
    pub off_hand: bool,
    /// When it meets the defender.
    pub hit_tick: u64,
    /// The flight one way, in ticks.
    pub flight: u64,
}

impl World {
    /// A bolt that will be sent back leaves the barrel (dropped when its round
    /// was cut short before that, like any shot) or meets the defender.
    ///
    /// As it leaves, the defender's immunity, resistance and reduction cut the
    /// damage, its shields and other limited protections used up as by a hit;
    /// `parts` is then the one part that is left. When it meets the defender
    /// the weapon's on-hit properties are tried on it, and the bolt turns back
    /// whether or not the defender still lives. A bolt with no damage left does
    /// nothing more.
    pub(crate) fn deflected_bolt_flies(&mut self, mut bolt: Box<DeflectedBolt>) {
        let now = self.now();
        if let Some(round) = bolt.round.take() {
            let fired = self
                .script
                .as_deref()
                .and_then(|s| s.objects.get(&bolt.actor))
                .and_then(|o| o.actions.iter().find(|q| q.id == bolt.action))
                .is_some_and(|q| {
                    matches!(&q.action, Action::Attack(a)
                        if a.round.as_ref().is_some_and(|r| r.index == round))
                });
            if fired {
                let left = self.cut_by_defender(&bolt);
                bolt.parts = vec![(left, bolt.parts.first().map_or(0, |p| p.1))];
                self.queue_job(bolt.hit_tick.max(now), Job::DeflectedBolt { bolt });
            }
            return;
        }
        let DeflectedBolt {
            actor,
            action,
            target,
            parts,
            off_hand,
            flight,
            ..
        } = *bolt;
        let amount = parts.iter().fold(0i32, |s, p| s.saturating_add(p.0));
        if self.entities.contains_key(&actor) && !self.is_dead(target) {
            self.apply_on_hit_properties(actor, target, off_hand);
        }
        if amount > 0 {
            self.queue_job(
                now.saturating_add(flight),
                Job::ReturnedBolt {
                    actor,
                    action,
                    amount,
                    damage_type: parts.first().map_or(0, |p| p.1),
                },
            );
        }
    }

    /// What the defender leaves of the damage `bolt` will carry back: nothing
    /// where an ordinary hit would not have been felt.
    fn cut_by_defender(&mut self, bolt: &DeflectedBolt) -> i32 {
        let by_party = self.control.in_party(bolt.actor);
        let untouchable = self
            .sheet(bolt.target)
            .is_some_and(|s| s.plot || (by_party && s.min_one_hp && s.hit_points <= 1));
        if untouchable {
            return 0;
        }
        let power = self.weapon_damage_power(bolt.actor, bolt.off_hand);
        self.mitigate_parts(bolt.target, &bolt.parts, power)
            .iter()
            .fold(0i32, |s, v| s.saturating_add(*v))
    }

    /// A bolt sent back reaches its shooter; one dead or gone takes nothing.
    pub(crate) fn returned_bolt_arrives(
        &mut self,
        actor: EntityId,
        action: cotoroid_protocol::ActionId,
        amount: i32,
        damage_type: i32,
    ) {
        if !self.entities.contains_key(&actor) || self.is_dead(actor) {
            self.combat.stats.hits_dropped += 1;
            return;
        }
        let _ = self.apply_returned_damage(
            actor,
            amount,
            damage_type,
            cotoroid_protocol::DamageCause::Attack(action),
        );
    }

    /// The attacker as the profile choice sees it: its
    /// appearance row, and whether that is a small or large non-humanoid.
    #[must_use]
    pub(crate) fn shooter(&self, attacker: EntityId) -> Shooter {
        Shooter {
            appearance: self.sheet(attacker).map_or(0, |s| s.appearance),
            non_humanoid: self.is_simple_creature(attacker),
        }
    }

    /// A shot leaves the barrel: the damage its attack
    /// carries leaves the shooter's round for a [`Job::RangedDamage`] that
    /// falls due when the bolt arrives. A round that is gone (the attack was
    /// cancelled before the discharge) submits nothing, as before; one that
    /// is still there submits, whatever happens to the shooter afterwards.
    pub(crate) fn ranged_discharge(
        &mut self,
        actor: EntityId,
        action: cotoroid_protocol::ActionId,
        round: u32,
        slot: u32,
    ) {
        let now = self.now();
        let knocks = self.power_mode_knocks(actor);
        let Some(queued) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.objects.get_mut(&actor))
            .and_then(|o| o.actions.iter_mut().find(|q| q.id == action))
        else {
            return;
        };
        let Action::Attack(a) = &mut queued.action else {
            return;
        };
        let target = a.target;
        let Some(r) = a.round.as_mut().filter(|r| r.index == round) else {
            return;
        };
        let mode_stun = if slot == 0 {
            super::rounds::strike_mode(r, knocks)
        } else {
            None
        };
        let (hit_tick, pending, off_hand, shot_off_hand) = match slot.checked_sub(1) {
            None => (r.hit_tick, r.pending.take(), false, r.shot_off_hand),
            Some(i) => match r.extra.get_mut(i as usize) {
                Some(h) => (h.hit_tick, h.pending.take(), h.off_hand, h.shot_off_hand),
                None => return,
            },
        };
        if let Some((amount, damage_type)) = pending {
            self.queue_job(
                hit_tick.max(now),
                Job::RangedDamage {
                    actor,
                    action,
                    target,
                    amount,
                    damage_type,
                    off_hand,
                    shot_off_hand,
                    mode_stun,
                },
            );
        }
    }

    /// Submitted damage arrives. The shooter may be dead,
    /// or have moved on to another order, or be gone; the damage lands when
    /// due on a target that still exists and is alive, and is dropped
    /// otherwise (the target's own rules, plot and the like, apply as to any
    /// damage). A shooter that no longer exists is no source.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ranged_damage_arrives(
        &mut self,
        actor: EntityId,
        action: cotoroid_protocol::ActionId,
        target: EntityId,
        amount: i32,
        damage_type: i32,
        off_hand: bool,
        shot_off_hand: Option<bool>,
        mode_stun: Option<cotoroid_protocol::AttackMode>,
    ) {
        if !self.entities.contains_key(&target) || self.is_dead(target) {
            self.combat.stats.hits_dropped += 1;
            return;
        }
        let source = self.entities.contains_key(&actor).then_some(actor);
        // The roll's typed parts were kept under the hand that rolled
        // it; the weapon the blow is attributed to is the one the shot's mask
        // names, when the profile has a mask.
        let parts = self.hit_parts(actor, action, off_hand, amount, damage_type);
        let off_hand = shot_off_hand.unwrap_or(off_hand);
        if source.is_some() {
            self.note_strike_weapon(actor, off_hand);
        }
        let power = self.weapon_damage_power(actor, off_hand);
        let _ = self.apply_damage_parts(
            target,
            source,
            &parts,
            power,
            cotoroid_protocol::DamageCause::Attack(action),
        );
        if source.is_some() {
            self.apply_on_hit_properties(actor, target, off_hand);
            if let Some(mode) = mode_stun {
                self.apply_mode_strike(actor, target, mode);
            }
        }
    }

    /// The shots of a ranged attack by `attacker` on `target` playing `clip`
    /// (combat wield `wield`), or `None` when either has no position. The
    /// roll's shot is drawn on the attack-variant stream, never on the dice
    /// (one shot draws nothing); the flight is over the distance now, at the
    /// round's start.
    pub(crate) fn schedule_shots(
        &mut self,
        attacker: EntityId,
        target: EntityId,
        clip: Option<&str>,
        wield: u8,
    ) -> Option<Shots> {
        let v = self.schedule_volley(attacker, target, clip, wield, None, 1)?;
        Some(Shots {
            hit_offset: v.hit_offsets.first().copied().unwrap_or(RANGED_FIRE_TICK),
            roll: v.rolls.first().copied().unwrap_or(0),
            shot_hands: v.shot_hands,
            offsets: v.offsets,
        })
    }

    /// As [`Self::schedule_shots`] for `rolls` rolls: the rolls
    /// ride on that many distinct shots, each subset equally likely,
    /// drawn one shot at a time from those left on the
    /// attack-variant stream and given to the rolls in time order. With one
    /// roll this is the one draw of [`Self::schedule_shots`]. More rolls than
    /// shots (**provisional**): the rolls left over ride on the
    /// chosen shots again, in order.
    pub(crate) fn schedule_volley(
        &mut self,
        attacker: EntityId,
        target: EntityId,
        clip: Option<&str>,
        wield: u8,
        variant: Option<u8>,
        rolls: usize,
    ) -> Option<Volley> {
        let at = |id: EntityId| self.entities.get(&id).map(|e| e.position);
        let (from, to) = (at(attacker)?, at(target)?);
        let shooter = self.shooter(attacker);
        let profile = profile_for(shooter, clip, wield, variant);
        let mask = profile.as_ref().and_then(|p| p.mask);
        let offsets = profile.map_or_else(|| vec![RANGED_FIRE_TICK], |p| p.ticks);
        let shot_hands: Vec<bool> = if mask.is_some() {
            (0..offsets.len())
                .map(|i| shot_off_hand(mask, i).unwrap_or(false))
                .collect()
        } else {
            Vec::new()
        };
        let mut pool: Vec<usize> = (0..offsets.len()).collect();
        let mut chosen: Vec<usize> = Vec::new();
        for _ in 0..rolls.max(1).min(offsets.len()) {
            let k = self.combat.variants.pick(pool.len());
            if k < pool.len() {
                chosen.push(pool.remove(k));
            }
        }
        chosen.sort_unstable();
        if chosen.is_empty() {
            chosen.push(0);
        }
        let picks: Vec<usize> = (0..rolls.max(1))
            .map(|j| chosen.get(j % chosen.len()).copied().unwrap_or(0))
            .collect();
        let hit_offsets = picks
            .iter()
            .map(|i| {
                shot_hit_offset(
                    offsets.get(*i).copied().unwrap_or(RANGED_FIRE_TICK),
                    from,
                    to,
                )
            })
            .collect();
        let hands = picks.iter().map(|i| shot_off_hand(mask, *i)).collect();
        Some(Volley {
            shot_hands,
            hands,
            rolls: picks
                .iter()
                .map(|i| u32::try_from(*i).unwrap_or(0))
                .collect(),
            hit_offsets,
            offsets,
        })
    }
}

/// The discharge profiles: the blaster clip family, the
/// clip variant, and the shot offsets in milliseconds on the exchange clock
/// (every value is a whole 60 Hz frame, rounded to the millisecond).
pub const DISCHARGE_PROFILES: &[(u8, u8, &[u16])] = &[
    (5, 1, &[467, 967]),
    (5, 2, &[267, 500, 900, 1133]),
    (5, 3, &[1133]),
    (5, 4, &[900]),
    (6, 1, &[233, 400, 833, 1000]),
    (6, 2, &[233, 400, 633, 800, 1033, 1200]),
    (6, 3, &[1000, 1000]),
    (6, 4, &[900]),
    (7, 1, &[200, 633, 1200]),
    (7, 2, &[67, 300, 600, 800, 1000, 1300]),
    (7, 3, &[1000]),
    (7, 4, &[900]),
    (9, 1, &[200, 266, 633, 700, 1200, 1267]),
    (
        9,
        2,
        &[
            67, 133, 300, 367, 600, 667, 800, 867, 1000, 1067, 1300, 1367,
        ],
    ),
    (9, 3, &[1000, 1067]),
    (9, 4, &[900]),
];

/// The `appearance.2da` rows of the alternate group
/// (**appearance category 3**, the HK-47 archetype): the rows whose model is
/// the HK-47 droid's. The local table has no column that holds 3 for them, so
/// the group is a list of rows (**provisional**). It is the
/// appearance, not the racial type, that selects the alternate profiles.
pub const ALTERNATE_APPEARANCES: &[i32] = &[1, 3];

/// The alternate profiles `3-P1`..`3-H4`, complete: the clip family,
/// the variant and the offsets in milliseconds.
pub const ALTERNATE_PROFILES: &[(u8, u8, &[u16])] = &[
    (5, 1, &[167, 567]),
    (5, 2, &[200, 333, 767, 933]),
    (5, 3, &[800]),
    (5, 4, &[867]),
    (6, 1, &[167, 233, 600, 633]),
    (6, 2, &[167, 333, 500, 833, 967, 1133]),
    (6, 3, &[800, 833]),
    (6, 4, &[867]),
    (7, 1, &[200, 467, 733]),
    (7, 2, &[200, 367, 533, 833, 1033, 1200]),
    (7, 3, &[833]),
    (7, 4, &[867]),
    (9, 1, &[200, 467, 733]),
    (9, 2, &[200, 367, 533, 833, 1033, 1200]),
    (9, 3, &[833]),
    (9, 4, &[867]),
];

/// The per-shot hand masks of the ordinary profiles: clip family,
/// variant, and one character per shot, `0` the main (right) hand and `1`
/// the off (left) hand. A profile with no mask, and a shot beyond the mask's
/// length, is the main hand.
pub const HAND_MASKS: &[(u8, u8, &str)] = &[(6, 1, "1010"), (6, 2, "101010"), (6, 3, "01")];

/// The masks of the alternate profiles (`3-Q1`..`3-Q4`).
pub const ALTERNATE_HAND_MASKS: &[(u8, u8, &str)] =
    &[(6, 1, "0101"), (6, 2, "000111"), (6, 3, "01"), (6, 4, "01")];

/// One row of the non-humanoid table: the `appearance.2da` row, the profile
/// suffix (1 ordinary, 2 Rapid Shot, 3 Sniper Shot), the shot offsets in
/// milliseconds and the hand mask (empty for none).
pub type NonHumanoidProfile = (i32, u8, &'static [u16], &'static str);

/// The profiles of the non-humanoid appearances (small or large
/// posture: the Selkath, the ranged droids, the turrets), which bypass P, Q, R
/// and H. There is no Power Blast row. The Probe Droid's Sniper Shot declares
/// two shots and gives one timing; the one given is used (unknown). The
/// Mark IV Droid's Rapid Shot mask is shorter than its eight shots, so its
/// last two use the main hand.
pub const NON_HUMANOID_PROFILES: &[NonHumanoidProfile] = &[
    (40, 1, &[467, 967], ""),
    (40, 2, &[267, 500, 900, 1133], ""),
    (56, 1, &[200, 633, 1200], ""),
    (56, 2, &[100, 300, 600, 833, 1067, 1333], ""),
    (56, 3, &[967], ""),
    (59, 1, &[133, 300, 833, 933], "0101"),
    (59, 2, &[33, 167, 367, 533, 733, 900, 1100, 1267], "010101"),
    (59, 3, &[967, 967], "01"),
    (60, 1, &[100, 267, 867, 1033], "1010"),
    (60, 2, &[33, 67, 333, 400, 767, 800, 1067, 1100], "10101010"),
    (60, 3, &[1000, 1000], "10"),
    (62, 1, &[167, 1033], ""),
    (62, 2, &[433, 567, 700, 833], ""),
    (62, 3, &[1000], ""),
    (64, 1, &[233, 500, 967, 1233], "0101"),
    (64, 2, &[133, 133, 367, 367, 633, 633, 867, 867], "01010101"),
    (64, 3, &[1000, 1000], "01"),
    (65, 1, &[433, 900], ""),
    (65, 2, &[0, 367, 733, 1100], ""),
    (65, 3, &[967], ""),
    (66, 1, &[167, 633, 1167], ""),
    (66, 2, &[67, 300, 567, 800, 1033, 1300], ""),
    (66, 3, &[1000], ""),
    (182, 1, &[0], ""),
    (182, 2, &[0], ""),
    (182, 3, &[1000], ""),
    (183, 1, &[0], ""),
    (183, 2, &[0], ""),
    (183, 3, &[1033], ""),
];

/// The attacker as the profile choice sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shooter {
    /// The `appearance.2da` row.
    pub appearance: i32,
    /// Small or large non-humanoid posture (`modeltype` S or L): the
    /// equipped weapon's family does not choose the profile.
    pub non_humanoid: bool,
}

impl Shooter {
    /// An ordinary humanoid shooter of no listed appearance.
    pub const HUMANOID: Self = Self {
        appearance: 0,
        non_humanoid: false,
    };

    /// Whether the shooter's appearance is in the alternate group.
    #[must_use]
    pub fn alternate(self) -> bool {
        !self.non_humanoid && ALTERNATE_APPEARANCES.contains(&self.appearance)
    }
}

/// The shots of a profile: offsets in ticks, and the hand mask if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    /// When each shot leaves the barrel, in ticks.
    pub ticks: Vec<u64>,
    /// The hand mask of [`HAND_MASKS`] style, `None` for no mask.
    pub mask: Option<&'static str>,
}

/// Whether shot `index` of a profile with `mask` is fired by the off hand:
/// `None` for a profile with no mask, else the mask's character, the
/// main hand beyond its length.
#[must_use]
pub fn shot_off_hand(mask: Option<&str>, index: usize) -> Option<bool> {
    mask.map(|m| m.as_bytes().get(index) == Some(&b'1'))
}

/// The family and variant of a blaster attack clip, `b<w>a<k>`.
#[must_use]
pub fn blaster_clip(clip: &str) -> Option<(u8, u8)> {
    let rest = clip.strip_prefix('b')?;
    let (w, k) = rest.split_once('a')?;
    let (w, k) = (w.parse::<u8>().ok()?, k.parse::<u8>().ok()?);
    Some((w, k))
}

fn to_ticks(ms: &[u16]) -> Vec<u64> {
    ms.iter()
        .map(|ms| (u64::from(*ms) * 60 + 500) / 1000)
        .collect()
}

/// The shot offsets in ticks of the humanoid profile of clip family `wield`,
/// variant `variant` (the alternate table for `alternate`), or `None` when
/// has none.
#[must_use]
pub fn profile_ticks(wield: u8, variant: u8, alternate: bool) -> Option<Vec<u64>> {
    humanoid_profile(wield, variant, alternate).map(|p| p.ticks)
}

fn humanoid_profile(wield: u8, variant: u8, alternate: bool) -> Option<Profile> {
    let table = if alternate {
        ALTERNATE_PROFILES
    } else {
        DISCHARGE_PROFILES
    };
    let masks = if alternate {
        ALTERNATE_HAND_MASKS
    } else {
        HAND_MASKS
    };
    let (_, _, ms) = table
        .iter()
        .find(|(w, k, _)| *w == wield && *k == variant)?;
    Some(Profile {
        ticks: to_ticks(ms),
        mask: masks
            .iter()
            .find(|(w, k, _)| *w == wield && *k == variant)
            .map(|(_, _, m)| *m),
    })
}

fn non_humanoid_profile(appearance: i32, variant: u8) -> Option<Profile> {
    let find = |v: u8| {
        NON_HUMANOID_PROFILES
            .iter()
            .find(|(a, k, _, _)| *a == appearance && *k == v)
    };
    // A suffix the appearance has no row for (Power Blast, Selkath Sniper
    // Shot) takes its ordinary profile (unauthored, unknown).
    let (_, _, ms, mask) = find(variant).or_else(|| find(1))?;
    Some(Profile {
        ticks: to_ticks(ms),
        mask: (!mask.is_empty()).then_some(*mask),
    })
}

/// The profile of a ranged attack by `shooter` playing `clip` (combat wield
/// `wield`; `variant` the profile suffix a mode asks for, which only a
/// non-humanoid shooter reads, as its clips are not `b<w>a<k>`): a non-humanoid
/// shooter's appearance row, else the clip's humanoid profile,
/// else the ordinary profile of the wield; `None` when there is none.
#[must_use]
pub fn profile_for(
    shooter: Shooter,
    clip: Option<&str>,
    wield: u8,
    variant: Option<u8>,
) -> Option<Profile> {
    let named = clip.and_then(blaster_clip);
    if shooter.non_humanoid {
        let k = variant.or(named.map(|(_, k)| k)).unwrap_or(1);
        return non_humanoid_profile(shooter.appearance, k);
    }
    let alternate = shooter.alternate();
    named
        .and_then(|(w, k)| humanoid_profile(w, k, alternate))
        .or_else(|| humanoid_profile(wield, 1, alternate))
}

/// The shot offsets in ticks of a ranged attack (see [`profile_for`]), one
/// shot at [`RANGED_FIRE_TICK`] when no profile applies.
#[must_use]
pub fn shot_ticks(
    shooter: Shooter,
    clip: Option<&str>,
    wield: u8,
    variant: Option<u8>,
) -> Vec<u64> {
    profile_for(shooter, clip, wield, variant).map_or_else(|| vec![RANGED_FIRE_TICK], |p| p.ticks)
}

/// The shot count of the profile a ranged attack fires (see
/// [`profile_for`]), or `None` when it falls back to the one shot no profile
/// gives.
#[must_use]
pub fn profile_shots(
    shooter: Shooter,
    clip: Option<&str>,
    wield: u8,
    variant: Option<u8>,
) -> Option<usize> {
    profile_for(shooter, clip, wield, variant).map(|p| p.ticks.len())
}

/// Ticks a bolt takes over the distance between two positions at
/// [`BOLT_SPEED_MM_PER_TICK`] (rounded up), within [`BOLT_FLIGHT_TICKS`].
#[must_use]
pub fn bolt_flight_ticks(from: Position, to: Position) -> u64 {
    let d = |a: i64, b: i64| i128::from(a.saturating_sub(b));
    let (dx, dy, dz) = (
        d(to.x_mm, from.x_mm),
        d(to.y_mm, from.y_mm),
        d(to.z_mm, from.z_mm),
    );
    let dist = (dx * dx + dy * dy + dz * dz).isqrt();
    let speed = i128::from(BOLT_SPEED_MM_PER_TICK);
    let flight = u64::try_from((dist + speed - 1) / speed).unwrap_or(u64::MAX);
    flight.clamp(BOLT_FLIGHT_TICKS.0, BOLT_FLIGHT_TICKS.1)
}

/// The hit offset of a shot fired `shot` ticks into the round: the shot
/// plus the bolt's flight, within the round.
#[must_use]
pub fn shot_hit_offset(shot: u64, from: Position, to: Position) -> u64 {
    shot.saturating_add(bolt_flight_ticks(from, to))
        .min(ROUND_TICKS - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The profiles, in ticks: every offset is a whole
    /// frame, so the conversion is exact.
    #[test]
    fn the_discharge_profiles_are_whole_frames() {
        assert_eq!(profile_ticks(5, 1, false), Some(vec![28, 58]));
        assert_eq!(profile_ticks(6, 1, false), Some(vec![14, 24, 50, 60]));
        assert_eq!(profile_ticks(7, 1, false), Some(vec![12, 38, 72]));
        assert_eq!(
            profile_ticks(9, 1, false),
            Some(vec![12, 16, 38, 42, 72, 76])
        );
        assert_eq!(
            profile_ticks(6, 3, false),
            Some(vec![60, 60]),
            "co-timed shots stay separate"
        );
        assert_eq!(profile_ticks(9, 2, false).map(|t| t.len()), Some(12));
        assert_eq!(profile_ticks(9, 3, false), Some(vec![60, 64]), "H3");
        assert_eq!(profile_ticks(9, 5, false), None);
        // Each offset is within a millisecond of its tick.
        for (_, _, ms) in DISCHARGE_PROFILES {
            for ms in *ms {
                let scaled = u64::from(*ms) * 60;
                let tick = (scaled + 500) / 1000;
                assert!((tick * 1000).abs_diff(scaled) <= 60, "{ms} ms");
            }
        }
    }

    const HUMAN: Shooter = Shooter::HUMANOID;
    const HK: Shooter = Shooter {
        appearance: 3,
        non_humanoid: false,
    };

    fn droid(appearance: i32) -> Shooter {
        Shooter {
            appearance,
            non_humanoid: true,
        }
    }

    /// The alternate group is an appearance category, complete
    /// for all sixteen profiles; the racial type no longer decides it.
    #[test]
    fn the_alternate_profiles_are_complete() {
        assert_eq!(profile_ticks(5, 1, true), Some(vec![10, 34]));
        assert_eq!(profile_ticks(6, 1, true), Some(vec![10, 14, 36, 38]));
        assert_eq!(profile_ticks(5, 1, false), Some(vec![28, 58]));
        assert_eq!(ALTERNATE_PROFILES.len(), DISCHARGE_PROFILES.len());
        for (w, k, ms) in DISCHARGE_PROFILES {
            let alt = ALTERNATE_PROFILES
                .iter()
                .find(|(a, b, _)| a == w && b == k)
                .expect("every profile has an alternate");
            if (*w, *k) != (9, 1) && (*w, *k) != (9, 2) {
                assert!(alt.2.len() <= ms.len());
            }
        }
        // Spot checks against the table: 3-Q4 is one shot at 867 ms, 3-H1
        // has three shots where H1 has six.
        assert_eq!(profile_ticks(6, 4, true), Some(vec![52]));
        assert_eq!(profile_ticks(9, 1, true).map(|t| t.len()), Some(3));
        assert_eq!(profile_ticks(9, 1, false).map(|t| t.len()), Some(6));
        assert_eq!(profile_ticks(9, 2, true).map(|t| t.len()), Some(6));
        assert_eq!(profile_ticks(7, 3, true), Some(vec![50]));
        assert_eq!(profile_ticks(6, 3, true), Some(vec![48, 50]));
        // The appearance, not the racial type, selects the branch.
        assert_eq!(shot_ticks(HK, Some("b5a1"), 5, None), vec![10, 34]);
        assert_eq!(shot_ticks(HUMAN, Some("b5a1"), 5, None), vec![28, 58]);
        assert!(HK.alternate() && !HUMAN.alternate());
        assert!(
            !Shooter {
                appearance: 3,
                non_humanoid: true
            }
            .alternate()
        );
    }

    /// H3 is two shots at 1000 and 1067 ms.
    #[test]
    fn h3_is_two_shots() {
        assert_eq!(profile_ticks(9, 3, false), Some(vec![60, 64]));
        assert_eq!(profile_shots(HUMAN, Some("b9a3"), 9, None), Some(2));
    }

    /// A non-humanoid appearance has its own table, whatever it
    /// wields; the suffix comes from the mode or the clip; one it has no row
    /// for takes its ordinary profile; a non-humanoid with no table has none.
    #[test]
    fn non_humanoid_appearances_have_their_own_tables() {
        // Selkath: the P1 and P2 timings.
        assert_eq!(shot_ticks(droid(40), None, 0, None), vec![28, 58]);
        assert_eq!(
            shot_ticks(droid(40), None, 7, Some(2)),
            vec![16, 30, 54, 68]
        );
        // Sniper Shot has no Selkath row: the ordinary profile.
        assert_eq!(shot_ticks(droid(40), None, 0, Some(3)), vec![28, 58]);
        // The clip names the suffix when no mode does; the mode wins.
        assert_eq!(profile_shots(droid(59), Some("b5a2"), 5, None), Some(8));
        assert_eq!(profile_shots(droid(59), Some("b5a2"), 5, Some(3)), Some(2));
        assert_eq!(profile_shots(droid(66), None, 0, Some(3)), Some(1));
        // Power Blast has no row: the ordinary profile.
        assert_eq!(profile_shots(droid(66), None, 0, Some(4)), Some(3));
        // Turrets fire at once; a shot at 0 is tick 0.
        assert_eq!(shot_ticks(droid(182), None, 0, None), vec![0]);
        assert_eq!(shot_ticks(droid(183), None, 0, Some(3)), vec![62]);
        // Sentry droid Rapid Shot: co-timed pairs stay separate shots.
        assert_eq!(
            shot_ticks(droid(64), None, 0, Some(2)),
            vec![8, 8, 22, 22, 38, 38, 52, 52]
        );
        // A non-humanoid with no table fires the one fallback shot, not a
        // humanoid profile of the clip or the wield.
        assert_eq!(profile_shots(droid(7), Some("b5a1"), 5, None), None);
        assert_eq!(
            shot_ticks(droid(7), Some("b5a1"), 5, None),
            vec![RANGED_FIRE_TICK]
        );
        // Every row's offsets are whole frames within a millisecond, and a
        // mask is no longer than its shots except the Mark IV's Rapid Shot.
        for (a, k, ms, mask) in NON_HUMANOID_PROFILES {
            for ms in *ms {
                let scaled = u64::from(*ms) * 60;
                assert!((((scaled + 500) / 1000) * 1000).abs_diff(scaled) <= 60);
            }
            assert!(mask.len() <= ms.len(), "{a} {k}");
        }
    }

    /// Masks, 0 main and 1 off; none when the profile has none; the
    /// main hand beyond a mask's end.
    #[test]
    fn hand_masks_follow_the_profile() {
        let hands = |s: Shooter, clip: &str, w: u8, v: Option<u8>| -> Option<Vec<bool>> {
            let p = profile_for(s, Some(clip), w, v)?;
            let m = p.mask?;
            Some(
                (0..p.ticks.len())
                    .map(|i| shot_off_hand(Some(m), i).unwrap_or(false))
                    .collect(),
            )
        };
        let t = true;
        let f = false;
        assert_eq!(hands(HUMAN, "b6a1", 6, None), Some(vec![t, f, t, f]));
        assert_eq!(hands(HUMAN, "b6a2", 6, None), Some(vec![t, f, t, f, t, f]));
        assert_eq!(hands(HUMAN, "b6a3", 6, None), Some(vec![f, t]));
        assert_eq!(hands(HUMAN, "b6a4", 6, None), None, "Q4 has no mask");
        assert_eq!(hands(HUMAN, "b5a1", 5, None), None);
        assert_eq!(hands(HK, "b6a1", 6, None), Some(vec![f, t, f, t]));
        assert_eq!(hands(HK, "b6a2", 6, None), Some(vec![f, f, f, t, t, t]));
        assert_eq!(hands(HK, "b6a3", 6, None), Some(vec![f, t]));
        assert_eq!(hands(HK, "b6a4", 6, None), Some(vec![f]));
        // Mark IV: Rapid Shot has eight shots and a six-character mask.
        assert_eq!(hands(droid(59), "x", 0, Some(2)).map(|h| h.len()), Some(8));
        let h = hands(droid(59), "x", 0, Some(2)).expect("mask");
        assert_eq!(&h[..6], &[f, t, f, t, f, t]);
        assert_eq!(&h[6..], &[f, f], "beyond the mask: the main hand");
        assert_eq!(hands(droid(60), "x", 0, None), Some(vec![t, f, t, f]));
        assert_eq!(hands(droid(60), "x", 0, Some(3)), Some(vec![t, f]));
        assert_eq!(hands(droid(64), "x", 0, Some(2)).map(|h| h.len()), Some(8));
        assert_eq!(hands(droid(64), "x", 0, Some(3)), Some(vec![f, t]));
        assert_eq!(hands(droid(56), "x", 0, None), None);
        assert_eq!(shot_off_hand(None, 0), None);
    }

    #[test]
    fn a_clip_names_its_profile_and_a_wield_backs_it_up() {
        assert_eq!(blaster_clip("b7a3"), Some((7, 3)));
        assert_eq!(blaster_clip("g5a1"), None);
        assert_eq!(blaster_clip("bxa1"), None);
        assert_eq!(shot_ticks(HUMAN, Some("b5a1"), 5, None), vec![28, 58]);
        assert_eq!(shot_ticks(HUMAN, Some("b7a3"), 7, None), vec![60]);
        // Not a blaster clip: the wield's ordinary profile.
        assert_eq!(shot_ticks(HUMAN, Some("g8a1"), 7, None), vec![12, 38, 72]);
        // No profile at all: one shot at the provisional fire tick.
        assert_eq!(
            shot_ticks(HUMAN, Some("b9a5"), 0, None),
            vec![RANGED_FIRE_TICK]
        );
        assert_eq!(shot_ticks(HUMAN, None, 0, None), vec![RANGED_FIRE_TICK]);
        // The profile's shot count, none for the fallback shot.
        assert_eq!(profile_shots(HUMAN, Some("b6a4"), 6, None), Some(1));
        assert_eq!(profile_shots(HUMAN, Some("b6a2"), 6, None), Some(6));
        assert_eq!(profile_shots(HUMAN, Some("g8a1"), 7, None), Some(3));
        assert_eq!(profile_shots(HUMAN, Some("b9a5"), 0, None), None);
        assert_eq!(profile_shots(HUMAN, None, 0, None), None);
    }

    fn at(x_mm: i64, y_mm: i64, z_mm: i64) -> Position {
        Position { x_mm, y_mm, z_mm }
    }

    /// The damage of a shot lands when its bolt arrives at 42 m/s.
    #[test]
    fn a_shot_lands_when_its_bolt_arrives() {
        assert_eq!(BOLT_SPEED_MM_PER_TICK * 60, 42_000);
        let o = at(0, 0, 0);
        // Point blank: the shortest flight.
        assert_eq!(shot_hit_offset(28, o, o), 30);
        // 3 m: 71.4 ms, 5 ticks; 15 m: 357 ms, 22 ticks ('s examples).
        assert_eq!(bolt_flight_ticks(o, at(3_000, 0, 0)), 5);
        assert_eq!(bolt_flight_ticks(o, at(15_000, 0, 0)), 22);
        // 7 m: 10 ticks; 7.001 m rounds up to 11.
        assert_eq!(shot_hit_offset(30, o, at(7_000, 0, 0)), 40);
        assert_eq!(shot_hit_offset(30, o, at(7_001, 0, 0)), 41);
        // Height counts: a 3-4-5 triangle of 2.1, 2.8 and 3.5 m.
        assert_eq!(bolt_flight_ticks(o, at(2_100, 0, 2_800)), 5);
        // Far away: the longest flight, still inside the round.
        assert_eq!(shot_hit_offset(30, o, at(100_000, 0, 0)), 90);
        assert!(shot_hit_offset(u64::MAX, o, at(i64::MAX, 0, 0)) < ROUND_TICKS);
        // Symmetric.
        let (a, b) = (at(-1_234, 5_678, 90), at(4_321, -876, -50));
        assert_eq!(bolt_flight_ticks(a, b), bolt_flight_ticks(b, a));
    }
}
