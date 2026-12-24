// SPDX-License-Identifier: GPL-3.0-or-later

//! The party tactician, phase 1 (ADR-0056): the attack mode a companion
//! fights with, chosen by expected value.
//!
//! The content's AI scripts still decide whom a companion attacks and with
//! which talent. When the party tactics setting is
//! [`PartyTactics::Smart`] and a script queues an attack for a companion (a
//! party member that is not the leader, with no action the player ordered,
//! in free play), `World::queue_script_mode_attack` asks
//! [`choose_attack_mode`] for the mode of that attack's first round and uses
//! its answer instead of the script's: plain, or the attack mode the member
//! knows that is expected to do the most. The target stays the script's.
//! With [`PartyTactics::Classic`] nothing here runs.
//!
//! # What a choice weighs
//!
//! * The damage the round is expected to deal: every attack of the round
//!   (main hand, a mode's extra attack, the off hand), each worked out exactly
//!   over the d20 by [`resolve::odds_full`] from `World::attack_inputs`,
//!   the same inputs a round is rolled from and `Query::AttackPreview`
//!   reads. So the real attack bonus, the target's real defence, the mode's
//!   attack and damage numbers, the weapon's dice and properties, the
//!   critical threat range (widened by a mode), the multiplier and
//!   confirmation, assured hits, concealment, deflection and critical
//!   immunity all count. Damage is before the target's resistance, as a
//!   preview's is.
//! * Less what the mode costs: a mode that lowers its user's defence (Flurry,
//!   Critical Strike, Sniper Shot) adds the damage the target is then
//!   expected to deal back to the member over one round, worked out the
//!   same way, when the target is a hostile creature that can fight.
//!
//! The ranged discharge cap is not weighed: it depends on
//! the clip the round draws, and a mode's own profile carries its extra shot.
//!
//! # Rules kept
//!
//! * Pure: nothing here changes the world, draws a die or reads a clock.
//! * Deterministic: integers only (thousandths of a hit point), candidates
//!   in a fixed order (plain first, then the modes by their feat row), a
//!   candidate replaces the one before only when strictly better, so ties go
//!   to plain, then to the lower feat.
//! * Data-driven: the modes a member knows are the ones the core already
//!   recognises from content ([`World::validate_mode`]: the feat chains of
//!   `nwscript.nss` and `feat.2da`, and the weapon's kind). No feat or
//!   spell row is named here.
//!
//! # Phase 2: powers, grenades and items
//!
//! A hostile talent (a Force power, a special ability or an item's power
//! whose `spells.2da` `hostilesetting` is 1) is valued by what its impact
//! script does, asked of the content on a copy of the world
//! ([`World::probe_talent`], `ai/probe.rs`): the hit points each creature
//! would lose, and how long a new holding effect (paralysis, stun, sleep,
//! horror, choke, push, confusion) would hold it, once with every save failed
//! and once with every save made. So a droid-only power is worth nothing on
//! an organic target (its script does nothing to it), a mind power nothing on
//! the immune (the save answers `Immune`), and an area power counts everyone
//! its script reaches. See [`talent_value`] for the sum.
//!
//! * **Chance to land:** the save the script asked, its DC and the target's
//!   bonus give the faces of the d20 that fail ([`SaveAsked`]), the Force
//!   resistance check it asked gives the share that gets through.
//! * **Refusals (`None`):** the talent harms a party member or a creature the
//!   member does not hold hostile; the target is out of the power's range,
//!   already affected by the same power, immune to it, or not a living
//!   hostile; the member cannot pay; paying would breach its heal reserve
//!   ([`heal_reserve`]); or the talent does nothing worth having.
//! * **Hooks:** the talent searches of the content's scripts
//!   (`GetCreatureTalentBest`, `GetCreatureTalentRandom`) answer the
//!   best-valued hostile talent ([`query_target`]), and a script's attack
//!   becomes a talent when one is worth clearly more ([`talent_instead`]).
//!   Heals, buffs and packs (non-hostile talents) are phase 3.
//!
//! # Phase 3: triage, buffs, targeting, joining
//!
//! See `ai/support.rs`: the best placed companion heals the member lowest
//! in proportion below a threshold, buffs are valued by what they save or
//! add over the rounds they last, a script attack may change its target
//! (the leader's, a finishing blow, a foe on a hurt member or a healer,
//! never a held foe while another is free), and idle companions join the
//! party's fights. The talent searches answer heals and buffs too, so no
//! Smart search falls back to Classic once a hostile is in sight.

use cotoroid_protocol::{
    AttackMode, EntityId, ItemId, Modifier, ModifierSource, PartyTactics, PlayContext, ScriptObject,
};

use super::TalentKind;
use super::probe::{ProbeAim, ProbeArea, SaveAsked, SaveCheck, TalentProbe, Touched};
use crate::combat::ROUND_TICKS;
use serde::{Deserialize, Serialize};

use crate::combat::resolve::{self, CRITICAL_WEIGHT_SCALE, D20, Odds};
use crate::combat::rounds::{AttackInputs, ModeUse};
use crate::combat::{Hostility, fights, hostility};
use crate::world::World;

/// What one round of attacks is expected to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExpectedAttack {
    /// The attacks of the round.
    pub attacks: u32,
    /// The first attack's chance to hit, out of
    /// [`resolve::HIT_WEIGHT_SCALE`].
    pub hit_weight: u32,
    /// The damage the whole round is expected to deal, in thousandths of a
    /// hit point (before the target's resistance and immunity).
    pub damage_milli: i64,
}

/// The damage one attack with these odds is expected to deal, in
/// thousandths of a hit point: the chance to hit times the mean damage of a
/// hit, plus the chance of a confirmed critical times what a critical adds
/// to the mean.
#[must_use]
pub fn expected_damage_milli(odds: &Odds) -> i64 {
    let hit_sum = (i64::from(odds.damage.0) + i64::from(odds.damage.1)).max(0);
    let crit_sum = (i64::from(odds.critical_damage.0) + i64::from(odds.critical_damage.1)).max(0);
    // hit_weight / 2000 * hit_sum / 2 + critical_weight / 40000 * diff / 2,
    // over the common denominator 80000.
    let numerator = i64::from(odds.hit_weight) * hit_sum * i64::from(D20)
        + i64::from(odds.critical_weight) * (crit_sum - hit_sum);
    numerator * 1000 / (2 * i64::from(CRITICAL_WEIGHT_SCALE))
}

/// The expectation of the round `inputs` describes, against `defence`
/// instead of the inputs' own defence.
#[must_use]
pub fn expected_round(inputs: &AttackInputs, defence: &[Modifier]) -> ExpectedAttack {
    let mut out = ExpectedAttack {
        attacks: u32::try_from(inputs.specs.len()).unwrap_or(u32::MAX),
        ..ExpectedAttack::default()
    };
    for (k, spec) in inputs.specs.iter().enumerate() {
        let odds = resolve::odds_full(
            &spec.weapon,
            &spec.bonus,
            defence,
            &spec.damage,
            &inputs.fx,
            &spec.extra,
            &spec.bonus_damage,
        );
        if k == 0 {
            out.hit_weight = odds.hit_weight;
        }
        out.damage_milli += expected_damage_milli(&odds);
    }
    out
}

/// What one round of `actor`'s attack on `target` with its weapon and `mode`
/// is expected to do. Side-effect free; the mode is taken as given (see
/// [`World::validate_mode`] for whether the actor may use it).
#[must_use]
pub fn expected_attack(
    world: &World,
    actor: EntityId,
    target: EntityId,
    mode: Option<ModeUse>,
) -> ExpectedAttack {
    let weapon = world.weapon_profile(actor);
    let inputs = world.attack_inputs(actor, target, &weapon, mode);
    expected_round(&inputs, &inputs.defence)
}

/// The damage `foe` is expected to deal `member` in one round more when the
/// member's defence is lowered by `-penalty` (a mode's defence number, 0 or
/// negative), in thousandths of a hit point. Zero when the foe cannot fight
/// the member back (dead, not a fighter, not hostile to it). A mode the
/// member is fighting with now is left out of its defence first.
#[must_use]
pub fn defence_cost_milli(world: &World, member: EntityId, foe: EntityId, penalty: i32) -> i64 {
    if penalty >= 0 || !strikes_back(world, foe, member) {
        return 0;
    }
    let weapon = world.weapon_profile(foe);
    let inputs = world.attack_inputs(foe, member, &weapon, None);
    let base: Vec<Modifier> = inputs
        .defence
        .iter()
        .filter(|m| m.source != ModifierSource::AttackMode)
        .copied()
        .collect();
    let mut lowered = base.clone();
    lowered.push(Modifier {
        source: ModifierSource::AttackMode,
        value: penalty,
    });
    let more = expected_round(&inputs, &lowered).damage_milli
        - expected_round(&inputs, &base).damage_milli;
    more.max(0)
}

/// Whether `foe` can fight `member` back.
fn strikes_back(world: &World, foe: EntityId, member: EntityId) -> bool {
    world.entities.get(&foe).is_some_and(|e| fights(e.kind))
        && !world.is_dead(foe)
        && hostility(world, foe, member) == Hostility::Hostile
}

/// The value of attacking `target` with `mode` for `member`: the damage
/// dealt less the mode's defence cost, in thousandths of a hit point.
#[must_use]
pub fn mode_score(world: &World, member: EntityId, target: EntityId, mode: Option<ModeUse>) -> i64 {
    let dealt = expected_attack(world, member, target, mode).damage_milli;
    let penalty = mode.map_or(0, |m| m.values(world.combat_traits()).defence);
    dealt - defence_cost_milli(world, member, target, penalty)
}

/// The attack modes `member` can use on its weapon now, at their highest
/// rank, ordered by feat row.
#[must_use]
pub fn usable_modes(world: &World, member: EntityId) -> Vec<ModeUse> {
    let mut modes: Vec<ModeUse> = AttackMode::ALL
        .into_iter()
        .filter_map(|m| world.validate_mode(member, m).ok())
        .collect();
    modes.sort_by_key(|m| (m.feat, m.rank));
    modes
}

/// The mode `member` is expected to do best with against `target`: plain
/// (`None`) or one of [`usable_modes`], by [`mode_score`]; ties go to plain,
/// then to the lower feat row.
#[must_use]
pub fn choose_attack_mode(world: &World, member: EntityId, target: EntityId) -> Option<ModeUse> {
    // (Decision 13) A Conserve companion attacks plainly.
    if !super::stance::knobs(world, member).modes {
        return None;
    }
    let mut best = (mode_score(world, member, target, None), None);
    for mode in usable_modes(world, member) {
        let score = mode_score(world, member, target, Some(mode));
        if score > best.0 {
            best = (score, Some(mode));
        }
    }
    best.1
}

/// Whether the tactician decides for `member` at all (ADR-0056): the
/// setting is Smart; the member is in the party and not its leader; it is
/// alive; it has no action the player ordered on its queue; the game is in
/// free play and the member takes no part in a conversation. Never inside
/// the copy of a world a talent is probed in.
#[must_use]
pub fn smart_member(world: &World, member: EntityId) -> bool {
    world.settings.party_tactics == PartyTactics::Smart
        && world.powers.probe.is_none()
        && world.control.in_party(member)
        && world.control.leader() != Some(member)
        && !world.is_dead(member)
        && world.control.context() == PlayContext::World
        && !world.in_conversation(ScriptObject::Entity(member))
        && !world
            .script
            .as_deref()
            .and_then(|s| s.objects.get(&member))
            .is_some_and(|o| o.actions.iter().any(|q| q.user))
}

/// (ADR-0056 decision 15) Whether `creature` is the one the
/// player controls and so takes the player's orders only: the setting is
/// Smart; it leads the party; the game is in free play and it takes no part
/// in a conversation. Its own content AI then queues no power, item use or
/// attack mode for it (`script::ai_routines`); a cutscene or a conversation
/// still may. Never inside the copy of a world a talent is probed in.
#[must_use]
pub fn takes_orders_only(world: &World, creature: EntityId) -> bool {
    world.settings.party_tactics == PartyTactics::Smart
        && world.powers.probe.is_none()
        && world.control.leader() == Some(creature)
        && world.control.context() == PlayContext::World
        && !world.in_conversation(ScriptObject::Entity(creature))
}

/// (ADR-0056 decision 12) Whether a use of the power `spell` from `item` by
/// `member` is kept for the player: the tactician decides for the member
/// ([`smart_member`]), the power is hostile (`hostilesetting` 1) and the
/// item is carried, not worn: a grenade or another consumable from the
/// party's one pack. Under Smart those are the player's alone; heals, packs
/// and stims (not hostile) and the powers of worn items stay the
/// tactician's.
#[must_use]
pub fn kept_for_player(world: &World, member: EntityId, spell: i32, item: Option<ItemId>) -> bool {
    item.is_some_and(|it| {
        !world
            .items
            .store
            .equipment(member)
            .iter()
            .any(|(_, worn)| *worn == it)
    }) && world.power(spell).is_some_and(|p| p.hostile)
        && smart_member(world, member)
}

/// Whether the tactician makes `member`'s combat choice against `target`
/// (ADR-0056): the setting is Smart; the member is in the party and not its
/// leader; it is alive; it has no action the player ordered on its queue;
/// the game is in free play and the member takes no part in a conversation;
/// and the target is a living hostile creature. Never inside the copy of a
/// world a talent is probed in (phase 2), so a probe never probes again.
#[must_use]
pub fn decides_for(world: &World, member: EntityId, target: EntityId) -> bool {
    smart_member(world, member)
        && world.entities.get(&target).is_some_and(|e| fights(e.kind))
        && !world.is_dead(target)
        && hostility(world, member, target) == Hostility::Hostile
}

/// (ADR-0056 decision 13) Whether the tactician makes `actor`'s combat choice
/// against `target`, for the party ([`decides_for`]) or, with the enemy
/// tactics Smart, for a creature hostile to the party
/// ([`super::enemy::enemy_decides_for`]).
#[must_use]
pub fn tactician_decides_for(world: &World, actor: EntityId, target: EntityId) -> bool {
    decides_for(world, actor, target) || super::enemy::enemy_decides_for(world, actor, target)
}

// ---- phase 2: powers, grenades and items ------------------------------------------

/// A talent replaces a script's attack only when it is worth this share
/// more than the attack's [`mode_score`] (whole per cent; provisional).
pub const TALENT_MARGIN_PERCENT: i64 = 25;
/// ... and at least this much more, in thousandths of a hit point
/// (provisional): a talent is not used to gain a fraction of a hit point.
pub const TALENT_MARGIN_MILLI: i64 = 1_000;
/// A foe below this share of its maximum hit points (whole per cent) is not
/// worth holding: a control power on it counts for nothing (provisional).
pub const CONTROL_MIN_HP_PERCENT: i64 = 25;
/// A hold counts for at most this many rounds (provisional): the foe may
/// die, or the fight end, before a longer hold runs out.
pub const CONTROL_ROUNDS_CAP: u64 = 4;
/// The targets a talent is weighed against: the script's own, then the
/// nearest hostiles the member sees, at most this many in all.
pub const MAX_TALENT_TARGETS: usize = 3;

/// A hostile talent a member may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TalentUse {
    /// The `spells.2da` row.
    pub spell: i32,
    /// The item it is used from (a grenade, an item's power).
    pub item: Option<ItemId>,
    /// One of the member's special abilities (cast at no cost).
    pub special: bool,
}

impl TalentUse {
    /// Whether using it spends the member's Force points.
    #[must_use]
    pub const fn costs_force(&self) -> bool {
        self.item.is_none() && !self.special
    }
}

/// The odds that a power gets past a target, as whole numbers: what the chain
/// tool's `power=auto` weighed (a Will save against the caster's save DC,
/// then what the combat hint says resistance and immunity remove).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LandOdds {
    /// The faces of the d20 on which the target's Will save fails, 0 to 20
    /// (no natural rule).
    pub save_fail_faces: u32,
    /// The share of the power the target's immunity and Force resistance
    /// remove, whole per cent (0 to 100).
    pub removed_percent: u32,
}

impl LandOdds {
    /// The chance it lands, out of 1000.
    #[must_use]
    pub fn permille(self) -> i64 {
        i64::from(self.save_fail_faces.min(20))
            * 50
            * (100 - i64::from(self.removed_percent.min(100)))
            / 100
    }
}

/// [`LandOdds`] of `caster`'s power `spell` on `target` by the plain model:
/// a Will save (save type 0) against [`World::power_save_dc`], and the share
/// [`World::attack_effectiveness`] says the target's immunity and Force
/// resistance remove (none when the hint refuses to judge). Reads only.
#[must_use]
pub fn will_odds(world: &World, caster: EntityId, target: EntityId, spell: i32) -> LandOdds {
    let dc = world.power_save_dc(caster, spell);
    let will: i32 = world
        .save_modifiers(target, cotoroid_protocol::SaveKind::Will, 0)
        .map_or(0, |v| v.iter().fold(0i32, |s, m| s.saturating_add(m.value)));
    let faces = (i64::from(dc) - i64::from(will) - 1).clamp(0, 20);
    let removed = world
        .attack_effectiveness(
            caster,
            target,
            cotoroid_protocol::HintAttack::Power { power: spell },
        )
        .map_or(0, |v| v.removed_percent.min(100));
    LandOdds {
        save_fail_faces: u32::try_from(faces).unwrap_or(0),
        removed_percent: removed,
    }
}

/// The most profiles a world keeps; past it the store is emptied (a
/// deterministic bound on a store that only grows when casters and targets
/// change).
pub const MAX_PROFILES: usize = 2048;
/// The most probe runs (copies of the world) the tactician makes in one
/// tick. A profile not yet known when the budget is spent counts as unknown
/// for that tick (its talent is not chosen) and is made on a later tick.
pub const MAX_PROBE_RUNS_PER_TICK: u32 = 4;

/// How a talent is used, for its profile: a Force cast, a special ability or
/// an item's power (the item's id is left out, so a new stack of the same
/// grenade keeps the profile).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum TalentVia {
    /// Paid with Force points.
    Force,
    /// A special ability.
    Special,
    /// An item's power.
    Item,
}

impl TalentUse {
    /// How it is used.
    #[must_use]
    pub const fn via(&self) -> TalentVia {
        if self.item.is_some() {
            TalentVia::Item
        } else if self.special {
            TalentVia::Special
        } else {
            TalentVia::Force
        }
    }
}

/// What of a target a power's script may branch on (its kind and its
/// defences): targets of one class share their profiles. Their saves, Force
/// resistance and hit points are weighed for each target.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TargetClass {
    /// `RACIAL_TYPE_*`.
    pub race: i32,
    /// The subrace.
    pub subrace: i32,
    /// The `IMMUNITY_TYPE_*` values below 64 it is immune to, as bits.
    pub immunities: u64,
    /// Its effects that resist, absorb, reduce or grant immunity (their
    /// debug form, sorted).
    pub defences: Vec<String>,
}

impl TargetClass {
    /// The class of `id`.
    #[must_use]
    pub fn of(world: &World, id: EntityId) -> Self {
        let (race, subrace) = world.sheet(id).map_or((-1, -1), |s| (s.race, s.subrace));
        let immunities = (1..64i32)
            .filter(|i| world.is_immune_to(id, *i))
            .fold(0u64, |m, i| m | (1u64 << i));
        let mut defences: Vec<String> = world
            .effects_of(id)
            .iter()
            .filter(|e| {
                let t = e.kind.type_constant();
                ["IMMUNITY", "RESIST", "REDUCTION", "ABSORB"]
                    .iter()
                    .any(|k| t.contains(k))
            })
            .map(|e| format!("{:?}", e.kind))
            .collect();
        defences.sort();
        Self {
            race,
            subrace,
            immunities,
            defences,
        }
    }
}

/// What of a caster a power's script reads: its save DC, levels, Force
/// caster level and what the power costs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CasterStamp {
    /// `GetSpellSaveDC`.
    pub dc: i32,
    /// Its levels in every class.
    pub levels: i32,
    /// Its Force caster level for the power.
    pub force_level: i32,
    /// The power's cost to it.
    pub cost: i32,
}

impl CasterStamp {
    /// The stamp of `member` for `spell`.
    #[must_use]
    pub fn of(world: &World, member: EntityId, spell: i32) -> Self {
        Self {
            dc: world.power_save_dc(member, spell),
            levels: world.sheet(member).map_or(0, |s| {
                s.classes
                    .iter()
                    .map(|c| i32::from(c.level).max(0))
                    .fold(0i32, i32::saturating_add)
            }),
            force_level: world.force_caster_level(Some(member), spell),
            cost: world.power_cost_split(member, spell).force,
        }
    }
}

/// The key of a profile: who uses which power how, its stamp, the target's
/// class, and whether the target is first brought down to 1 hit point (a
/// heal's profile).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ProfileKey {
    /// The user.
    pub member: EntityId,
    /// The `spells.2da` row.
    pub spell: i32,
    /// How it is used.
    pub via: TalentVia,
    /// The user's stamp.
    pub caster: CasterStamp,
    /// The target's class.
    pub target: TargetClass,
    /// A heal's profile (the target hurt first).
    pub hurt: bool,
    /// (Phase 3) Aimed at another party member (a heal or a buff on someone
    /// other than its user; a power that serves its user only does nothing
    /// there). Left out while false, so the keys made before phase 3 (on a
    /// hostile, or on the user itself) read as they were written.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ally: bool,
    /// Which way of asking the script made it ([`PROBE_REVISION`]); absent
    /// (0) before ADR-0056 amendment 3, and left out then, so that a save
    /// from before reads and writes the same.
    #[serde(default, skip_serializing_if = "is_first_probe")]
    pub probe: u8,
}

/// Whether a profile was made before [`PROBE_REVISION`] was counted.
#[allow(clippy::trivially_copy_pass_by_ref)] // serde's signature
const fn is_first_probe(v: &u8) -> bool {
    *v == 0
}

/// Raised when a probe asks a script in another way, so that answers a save
/// holds from before are asked for again. 1: the caster's record names the
/// target (ADR-0056 amendment 3).
pub const PROBE_REVISION: u8 = 1;

/// What a power's impact script does to a target of one class, from one
/// canonical probe ([`ProbeAim::canonical`]): the target alone with the
/// caster beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TalentProfile {
    /// What it does to the target when its save fails (or without a save).
    pub fail: Touched,
    /// What it does to the target when its save succeeds.
    pub saved: Touched,
    /// The save the script asks of the target (`None`: none, or immune).
    pub save: Option<SaveCheck>,
    /// The script checks the target's Force resistance.
    pub resisted: bool,
    /// The largest sphere the script searches.
    pub area: Option<ProbeArea>,
    /// The caster, standing beside the target, is harmed too: the blast does
    /// not spare the user's side.
    pub harms_friends: bool,
    /// Hit points the caster gains (a heal on itself).
    pub caster_gains: i32,
}

impl TalentProfile {
    /// The profile a canonical probe of `member` aimed at `target` gives.
    #[must_use]
    pub fn from_probe(probe: &TalentProbe, member: EntityId, target: EntityId) -> Self {
        let on = |m: &std::collections::BTreeMap<EntityId, Touched>, id: EntityId| {
            m.get(&id).copied().unwrap_or_default()
        };
        Self {
            fail: on(&probe.failed, target),
            saved: on(&probe.saved, target),
            save: probe.saves.get(&target).map(|s| s.0),
            resisted: probe.resisted.contains(&target),
            area: probe.area,
            harms_friends: member != target
                && (on(&probe.failed, member).harmed() || on(&probe.saved, member).harmed()),
            caster_gains: on(&probe.failed, member).gained,
        }
    }
}

/// Where profiles come from: probed every time ([`Direct`]), or from the
/// world's saved store within a per-tick budget ([`Stored`]).
pub trait ProfileSource {
    /// The profile of `member` using `talent` on `target` (`hurt`: brought
    /// down to 1 hit point first); `None` when the power has no script to
    /// ask, or the profile is not known and cannot be made now.
    fn profile(
        &mut self,
        world: &World,
        member: EntityId,
        talent: TalentUse,
        target: EntityId,
        hurt: bool,
    ) -> Option<TalentProfile>;
}

/// Probes every time (tests, tools, [`talent_value`]).
#[derive(Debug, Default)]
pub struct Direct;

impl ProfileSource for Direct {
    fn profile(
        &mut self,
        world: &World,
        member: EntityId,
        talent: TalentUse,
        target: EntityId,
        hurt: bool,
    ) -> Option<TalentProfile> {
        let aim = ProbeAim {
            target,
            hurt,
            canonical: true,
        };
        let probe = world.probe_talent(member, talent.spell, aim)?;
        Some(TalentProfile::from_probe(&probe, member, target))
    }
}

/// The world's profile store with this tick's probe budget.
#[derive(Debug, Default)]
pub struct Stored {
    store: std::collections::BTreeMap<ProfileKey, Option<TalentProfile>>,
    budget: u32,
    runs: u32,
}

impl ProfileSource for Stored {
    fn profile(
        &mut self,
        world: &World,
        member: EntityId,
        talent: TalentUse,
        target: EntityId,
        hurt: bool,
    ) -> Option<TalentProfile> {
        let key = ProfileKey {
            member,
            spell: talent.spell,
            via: talent.via(),
            caster: CasterStamp::of(world, member, talent.spell),
            target: TargetClass::of(world, target),
            hurt,
            ally: target != member
                && world.control.in_party(target)
                && world.control.in_party(member),
            probe: PROBE_REVISION,
        };
        if let Some(p) = self.store.get(&key) {
            return *p;
        }
        // A profile takes one or two runs: start one only while two remain.
        if self.budget < 2 {
            return None;
        }
        let aim = ProbeAim {
            target,
            hurt,
            canonical: true,
        };
        let (probe, runs) = world.probe_talent_runs(member, talent.spell, aim);
        self.budget = self.budget.saturating_sub(runs);
        self.runs += runs;
        let profile = probe.map(|p| TalentProfile::from_probe(&p, member, target));
        if self.store.len() >= MAX_PROFILES {
            self.store.clear();
        }
        self.store.insert(key, profile);
        profile
    }
}

/// The profile store of a world (saved with the game so that a restored
/// world knows what the one it was saved from knew; left out while empty,
/// as it is under Classic).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfileStore(pub std::collections::BTreeMap<ProfileKey, Option<TalentProfile>>);

impl ProfileStore {
    /// Whether it is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Serialize for ProfileStore {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(self.0.iter())
    }
}

impl<'de> Deserialize<'de> for ProfileStore {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v: Vec<(ProfileKey, Option<TalentProfile>)> = Vec::deserialize(d)?;
        Ok(Self(v.into_iter().collect()))
    }
}

/// The tactician's budget of probe runs for the tick in progress (not
/// saved: a restore starts a tick afresh).
#[derive(Debug, Clone, Copy, Default)]
pub struct ProbeBudget {
    tick: u64,
    used: u32,
}

/// Runs `f` with the world's profile store and what is left of this tick's
/// probe budget, then puts the store back and counts the runs.
pub(crate) fn with_store<T>(world: &mut World, f: impl FnOnce(&World, &mut Stored) -> T) -> T {
    let now = world.now();
    if world.ai.budget.tick != now {
        world.ai.budget = ProbeBudget { tick: now, used: 0 };
    }
    let mut src = Stored {
        store: std::mem::take(&mut world.ai.profiles.0),
        budget: MAX_PROBE_RUNS_PER_TICK.saturating_sub(world.ai.budget.used),
        runs: 0,
    };
    let out = f(world, &mut src);
    world.ai.profiles.0 = src.store;
    world.ai.budget.used = world.ai.budget.used.saturating_add(src.runs);
    world.ai.stats.tactics_probe_runs += u64::from(src.runs);
    out
}

/// The save bonus of `creature` against `check`.
fn save_bonus(world: &World, creature: EntityId, check: SaveCheck) -> i32 {
    world
        .save_modifiers(creature, check.save, check.save_type)
        .map_or(0, |v| v.iter().fold(0i32, |s, m| s.saturating_add(m.value)))
}

/// The chance, out of 1000, that a power with `profile` lands on `target`:
/// 0 when its script does not harm a target of that class; else the chance
/// the target's own save against the script's DC fails (1000 without a
/// save) times the share its Force resistance lets through, when the script
/// checks it.
#[must_use]
pub fn profile_land_chance(
    world: &World,
    caster: EntityId,
    spell: i32,
    target: EntityId,
    profile: &TalentProfile,
) -> i64 {
    if !profile.fail.harmed() {
        return 0;
    }
    fail_permille(world, target, profile) * kept_permille(world, caster, spell, target, profile)
        / 1000
}

fn fail_permille(world: &World, target: EntityId, profile: &TalentProfile) -> i64 {
    profile.save.map_or(1000, |s| {
        SaveAsked {
            bonus: save_bonus(world, target, s),
            dc: s.dc,
        }
        .fail_permille()
    })
}

fn kept_permille(
    world: &World,
    caster: EntityId,
    spell: i32,
    target: EntityId,
    profile: &TalentProfile,
) -> i64 {
    if !profile.resisted {
        1000
    } else if world.spell_immune_to(target, spell) {
        0
    } else {
        1000 - i64::from(world.force_resist_percent(caster, target, spell).min(100)) * 10
    }
}

/// The chance, out of 1000, that `caster`'s power `spell` lands on
/// `target`, from what its impact script does ([`TalentProfile`],
/// [`profile_land_chance`]). Falls back to [`will_odds`] when the power has
/// no script to ask.
#[must_use]
pub fn land_chance(world: &World, caster: EntityId, target: EntityId, spell: i32) -> i64 {
    let talent = TalentUse {
        spell,
        item: None,
        special: false,
    };
    match Direct.profile(world, caster, talent, target, false) {
        Some(p) => profile_land_chance(world, caster, spell, target, &p),
        None => will_odds(world, caster, target, spell).permille(),
    }
}

/// The planar distance between two entities, squared (mm²); `None` when
/// either is missing.
pub(crate) fn distance_sq(world: &World, a: EntityId, b: EntityId) -> Option<i128> {
    let p = world.entities.get(&a)?.position;
    let q = world.entities.get(&b)?.position;
    let dx = i128::from(p.x_mm - q.x_mm);
    let dy = i128::from(p.y_mm - q.y_mm);
    Some(dx * dx + dy * dy)
}

/// The damage `foe` is expected to deal in one round, in thousandths of a hit
/// point: against what it attacks now, else against `member`. Zero for a foe
/// that cannot fight.
#[must_use]
pub fn foe_round_damage(world: &World, foe: EntityId, member: EntityId) -> i64 {
    if !world.entities.get(&foe).is_some_and(|e| fights(e.kind)) || world.is_dead(foe) {
        return 0;
    }
    let victim = world
        .attempted_attack_target(foe)
        .filter(|v| world.contains(*v) && !world.is_dead(*v))
        .unwrap_or(member);
    expected_attack(world, foe, victim, None).damage_milli
}

/// What a change to a hostile `foe` is worth to `member`, in thousandths of
/// a hit point: the hit points it loses (no more than it has) and, when a
/// new effect holds it, the damage it is expected to deal per round times
/// the rounds held (at most [`CONTROL_ROUNDS_CAP`]). A hold counts nothing on
/// a foe already held, on one below [`CONTROL_MIN_HP_PERCENT`] of its hit
/// points, or on one the change kills.
#[must_use]
pub fn worth_milli(world: &World, member: EntityId, foe: EntityId, change: &Touched) -> i64 {
    let (hp, max) = (
        world.sheet(foe).map_or(0, |s| s.hit_points).max(0),
        world.max_vitality(foe).map_or(0, |v| v.0).max(1),
    );
    let lost = i64::from(change.lost.min(hp));
    let mut worth = lost * 1000;
    let holdable = change.held_ticks > 0
        && lost < i64::from(hp)
        && !world.is_debilitated(foe)
        && i64::from(hp) * 100 >= i64::from(max) * CONTROL_MIN_HP_PERCENT;
    if holdable {
        let rounds = change
            .held_ticks
            .div_ceil(ROUND_TICKS)
            .min(CONTROL_ROUNDS_CAP);
        // (Decision 13) A Support companion values holds more (Balanced: 100).
        let percent = super::stance::knobs(world, member).control_percent;
        worth +=
            foe_round_damage(world, foe, member) * i64::try_from(rounds).unwrap_or(0) * percent
                / 100;
    }
    worth
}

/// What a power with `profile` is expected to be worth on hostile `foe`:
/// the chance its save fails times the failed-save change plus the chance it
/// saves times the made-save change, times the share its Force resistance
/// lets through.
fn foe_value(
    world: &World,
    member: EntityId,
    spell: i32,
    foe: EntityId,
    profile: &TalentProfile,
) -> i64 {
    let fail = fail_permille(world, foe, profile);
    let on_fail = worth_milli(world, member, foe, &profile.fail);
    let on_save = worth_milli(world, member, foe, &profile.saved);
    let expected = (fail * on_fail + (1000 - fail) * on_save) / 1000;
    expected * kept_permille(world, member, spell, foe, profile) / 1000
}

/// Whether `member`'s power `spell` heals: its impact script, aimed at the
/// member brought down to 1 hit point on a copy of the world, gives it hit
/// points back.
fn heals_in(world: &World, member: EntityId, spell: i32, src: &mut impl ProfileSource) -> bool {
    let talent = TalentUse {
        spell,
        item: None,
        special: false,
    };
    src.profile(world, member, talent, member, true)
        .is_some_and(|p| p.fail.gained > 0)
}

/// Whether `member`'s power `spell` heals (see [`heal_reserve`]).
#[must_use]
pub fn heals(world: &World, member: EntityId, spell: i32) -> bool {
    heals_in(world, member, spell, &mut Direct)
}

pub(crate) fn heal_reserve_in(
    world: &World,
    member: EntityId,
    src: &mut impl ProfileSource,
) -> i32 {
    world
        .known_powers(member)
        .into_iter()
        .filter_map(|p| world.power_for(member, p).map(|row| (p, row)))
        .filter(|(_, row)| !row.hostile && row.cost > 0)
        .filter(|(p, _)| heals_in(world, member, *p, src))
        // The Force points it pays, not the evaluated cost.
        .map(|(p, _)| world.power_cost_split(member, p).force)
        .min()
        .unwrap_or(0)
}

/// The Force points `member` keeps for one heal: the lowest cost to it of
/// the healing powers it knows ([`heals`]), 0 when it knows none.
#[must_use]
pub fn heal_reserve(world: &World, member: EntityId) -> i32 {
    heal_reserve_in(world, member, &mut Direct)
}

/// Whether paying `cost` leaves `member` its heal reserve. The healing
/// powers are asked about only when the cost could breach the dearest
/// non-hostile power it knows.
pub(crate) fn keeps_reserve(
    world: &World,
    member: EntityId,
    cost: i32,
    src: &mut impl ProfileSource,
) -> bool {
    // (Decision 13) The stance says how many heals are kept back: none
    // (Aggressive), one (phases 2 to 4), two (Support).
    let heals = super::stance::knobs(world, member).reserve_heals;
    if heals <= 0 {
        return true;
    }
    let points = world.sheet(member).map_or(0, |s| s.force_points);
    let left = points.saturating_sub(cost.max(0));
    let dearest = world
        .known_powers(member)
        .into_iter()
        .filter_map(|p| world.power_for(member, p).map(|row| (p, row)))
        .filter(|(_, row)| !row.hostile)
        .map(|(p, _)| world.power_cost_split(member, p).force)
        .max()
        .unwrap_or(0);
    left >= dearest.saturating_mul(heals)
        || left >= heal_reserve_in(world, member, src).saturating_mul(heals)
}

/// [`talent_value`] with profiles from `src`.
pub fn talent_value_in(
    world: &World,
    member: EntityId,
    talent: TalentUse,
    target: EntityId,
    src: &mut impl ProfileSource,
) -> Option<i64> {
    let row = world.power_for(member, talent.spell)?;
    // (Decision 12) Never a carried grenade.
    if kept_for_player(world, member, talent.spell, talent.item) {
        return None;
    }
    if !row.hostile
        || !world.entities.get(&target).is_some_and(|e| fights(e.kind))
        || world.is_dead(target)
        || target == member
        || hostility(world, member, target) != Hostility::Hostile
    {
        return None;
    }
    if let Some(range) = row.range_mm {
        let reach = i128::from(range) * i128::from(range);
        if distance_sq(world, member, target)? > reach {
            return None;
        }
    }
    if talent.costs_force()
        && (!world.can_afford(member, talent.spell)
            || !keeps_reserve(
                world,
                member,
                world.power_cost_split(member, talent.spell).force,
                src,
            ))
    {
        return None;
    }
    if world.spell_immune_to(target, talent.spell)
        || world
            .effects_of(target)
            .iter()
            .any(|e| e.spell_id == talent.spell)
    {
        return None;
    }
    let aimed = src.profile(world, member, talent, target, false)?;
    // (Decision 13) A Conserve companion spends Force points on holds only.
    if talent.costs_force()
        && super::stance::knobs(world, member).force_only_control
        && aimed.fail.held_ticks == 0
        && aimed.saved.held_ticks == 0
    {
        return None;
    }
    // A blast that harms the user's side is refused when a friend is in it,
    // or may be by the time it lands (`blast_reaches_friend`).
    if blast_reaches_friend(world, member, &aimed, BlastAim::Object(target)) {
        return None;
    }
    let mut total = foe_value(world, member, talent.spell, target, &aimed);
    if let Some(area) = aimed.area {
        let centre = if area.at_caster { member } else { target };
        let reach = i128::from(area.radius_mm) * i128::from(area.radius_mm);
        let inside: Vec<EntityId> = world
            .entities
            .iter()
            .filter(|(id, e)| **id != target && fights(e.kind))
            .map(|(id, _)| *id)
            .filter(|id| !world.is_dead(*id))
            .filter(|id| distance_sq(world, centre, *id).is_some_and(|d| d <= reach))
            .collect();
        for id in inside {
            if is_friend(world, member, id) {
                continue;
            }
            if let Some(p) = src.profile(world, member, talent, id, false) {
                total += foe_value(world, member, talent.spell, id, &p);
            }
        }
    }
    (total > 0).then_some(total)
}

// ---- friendly fire (ADR-0056 decision 11.8) ----------------------------------------

/// Room added to a blast's radius when the tactician asks whether a friend
/// is in it (mm, provisional): what a friend may step in the time the blast
/// takes to land.
pub const FRIENDLY_FIRE_MARGIN_MM: i64 = 1_000;

/// Where a hostile talent is aimed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlastAim {
    /// At a creature or object: the blast lands where it is when the cast
    /// takes effect.
    Object(EntityId),
    /// At a place.
    Point(cotoroid_protocol::Position),
}

/// Whether `id` is on `member`'s side for a blast: the member itself, a
/// creature it does not hold hostile, and, for a party member, every other
/// party member. Relative to the acting creature (decision 13): for a hostile
/// creature the enemy tactician decides for, its own allies, never the party.
#[must_use]
pub fn is_friend(world: &World, member: EntityId, id: EntityId) -> bool {
    id == member
        || (world.control.in_party(member) && world.control.in_party(id))
        || hostility(world, member, id) != Hostility::Hostile
}

fn ground_within(a: cotoroid_protocol::Position, b: cotoroid_protocol::Position, mm: i64) -> bool {
    let dx = i128::from(a.x_mm) - i128::from(b.x_mm);
    let dy = i128::from(a.y_mm) - i128::from(b.y_mm);
    dx * dx + dy * dy <= i128::from(mm) * i128::from(mm)
}

/// The places a blast of `area` aimed at `aim` by `member` may land: the
/// caster for a sphere around it; the place aimed at; for a creature, where
/// it stands, where it is walking to, and, when it fights in melee, where it
/// will stop beside the creature it attacks (it closes on its victim while
/// the cast is thrown; [`World::attack_range_mm`] short of it).
#[must_use]
pub fn blast_centres(
    world: &World,
    member: EntityId,
    area: ProbeArea,
    aim: BlastAim,
) -> Vec<cotoroid_protocol::Position> {
    let spots = |id: EntityId| -> Vec<cotoroid_protocol::Position> {
        world
            .entities
            .get(&id)
            .map(|e| {
                let mut v = vec![e.position];
                v.extend(e.locomotion.goal());
                v
            })
            .unwrap_or_default()
    };
    if area.at_caster {
        return spots(member);
    }
    match aim {
        BlastAim::Point(p) => vec![p],
        BlastAim::Object(t) => {
            let mut out = spots(t);
            let weapon = world.weapon_profile(t);
            if let Some(at) = world.entities.get(&t).filter(|e| fights(e.kind))
                && !weapon.ranged
                && let Some(victim) = world.attempted_attack_target(t)
                && let Some(v) = world.entities.get(&victim)
            {
                out.push(melee_stop(
                    at.position,
                    v.position,
                    world.attack_range_mm(t, victim, &weapon),
                ));
            }
            out
        }
    }
}

/// Where a melee fighter at `from` closing on a victim at `to` stops: on the
/// line between them, `reach` from the victim (where it already is when it is
/// that close). Integers only.
fn melee_stop(
    from: cotoroid_protocol::Position,
    to: cotoroid_protocol::Position,
    reach: i64,
) -> cotoroid_protocol::Position {
    let dx = i128::from(from.x_mm) - i128::from(to.x_mm);
    let dy = i128::from(from.y_mm) - i128::from(to.y_mm);
    let d = (dx * dx + dy * dy).isqrt();
    let reach = i128::from(reach.max(0));
    if d <= reach || d == 0 {
        return from;
    }
    let at = |base: i64, delta: i128| -> i64 {
        i64::try_from(i128::from(base) + delta * reach / d).unwrap_or(base)
    };
    cotoroid_protocol::Position::new(at(to.x_mm, dx), at(to.y_mm, dy), to.z_mm)
}

/// Whether a talent with `profile`, aimed by `member` at `aim`, may catch a
/// friend ([`is_friend`]: the caster too) in its blast: the profile says its
/// script harms the user's side, and a living friend that fights stands, or
/// is walking to, within the blast's radius plus
/// [`FRIENDLY_FIRE_MARGIN_MM`] of any of the [`blast_centres`]. A talent
/// with no sphere touches only what it is aimed at.
#[must_use]
pub fn blast_reaches_friend(
    world: &World,
    member: EntityId,
    profile: &TalentProfile,
    aim: BlastAim,
) -> bool {
    if !profile.harms_friends {
        return false;
    }
    let Some(area) = profile.area else {
        return matches!(aim, BlastAim::Object(t) if t != member && is_friend(world, member, t));
    };
    let reach = area.radius_mm.saturating_add(FRIENDLY_FIRE_MARGIN_MM);
    let centres = blast_centres(world, member, area, aim);
    let aimed = match aim {
        BlastAim::Object(t) => Some(t),
        BlastAim::Point(_) => None,
    };
    world.entities.iter().any(|(id, e)| {
        Some(*id) != aimed
            && fights(e.kind)
            && !world.is_dead(*id)
            && is_friend(world, member, *id)
            && std::iter::once(e.position)
                .chain(e.locomotion.goal())
                .any(|s| centres.iter().any(|c| ground_within(s, *c, reach)))
    })
}

/// (ADR-0056 decision 11.8) Whether the tactician refuses `member`'s use of
/// `talent` at `aim` because its blast may catch a friend: the last check
/// before a cast is queued, whichever way the use came (the attack hook, an
/// answered talent search the script aims at its own target, a use at a
/// location). Only for a companion the tactician decides for and a hostile
/// power; the profile is the one for the creature aimed at, or, at a place,
/// for the living hostile creature nearest to it (else any profile of the
/// power already made). No profile: not refused.
pub(crate) fn friendly_fire_refused(
    world: &mut World,
    member: EntityId,
    talent: TalentUse,
    aim: BlastAim,
) -> bool {
    if !(smart_member(world, member) || super::enemy::smart_enemy(world, member))
        || !world
            .power_for(member, talent.spell)
            .is_some_and(|r| r.hostile)
    {
        return false;
    }
    // (Decision 12) A carried grenade is refused at the cast itself
    // (`tactics_grenades_withheld`), not counted here.
    let used = talent
        .item
        .filter(|it| world.holds_talent_item(member, *it))
        .or_else(|| world.item_for_talent(member, talent.spell));
    if kept_for_player(world, member, talent.spell, used) {
        return false;
    }
    let probe_at = match aim {
        BlastAim::Object(t) => Some(t),
        BlastAim::Point(p) => world
            .entities
            .iter()
            .filter(|(id, e)| {
                fights(e.kind) && !world.is_dead(**id) && !is_friend(world, member, **id)
            })
            .map(|(id, e)| {
                let dx = i128::from(e.position.x_mm) - i128::from(p.x_mm);
                let dy = i128::from(e.position.y_mm) - i128::from(p.y_mm);
                (dx * dx + dy * dy, *id)
            })
            .min()
            .map(|(_, id)| id),
    };
    let profile = probe_at
        .and_then(|t| with_store(world, |w, src| src.profile(w, member, talent, t, false)))
        .or_else(|| {
            world
                .ai
                .profiles
                .0
                .iter()
                .find(|(k, p)| {
                    k.member == member
                        && k.spell == talent.spell
                        && k.via == talent.via()
                        && !k.hurt
                        && p.is_some()
                })
                .and_then(|(_, p)| *p)
        });
    let refused = profile.is_some_and(|p| blast_reaches_friend(world, member, &p, aim));
    if refused {
        world.ai.stats.tactics_friendly_fire_refused += 1;
    }
    refused
}

/// The value of `member` using `talent` on `target`, in thousandths of a hit
/// point per round-equivalent (one use against one round of attacks), from
/// the talent's profiles ([`TalentProfile`]: what its impact script does to
/// a target of the target's class): over the target and every other
/// hostile creature in the script's blast, the chance its own save fails
/// times what the script does on a failed save plus the chance it saves
/// times what it does on a made save, times the share its Force resistance
/// lets through ([`worth_milli`]). Integers only; probes every time.
///
/// `None` (wasted or refused): the talent is not hostile (phase 3 handles
/// heals and buffs); the target is not a living hostile creature or is out
/// of the power's range; the target is spell-immune to it or already has an
/// effect of the same power; a Force cast the member cannot pay for, or
/// whose cost would breach its [`heal_reserve`]; the power has no impact
/// script to ask; a party member, the member itself or a creature it does not
/// hold hostile stands in the blast of a script that harms the user's side
/// ([`TalentProfile::harms_friends`]); or it is worth nothing.
#[must_use]
pub fn talent_value(
    world: &World,
    member: EntityId,
    talent: TalentUse,
    target: EntityId,
) -> Option<i64> {
    talent_value_in(world, member, talent, target, &mut Direct)
}

/// The hostile talents `member` may use now, in a fixed order: the powers it
/// knows (list order), its special abilities (with a class that is not a
/// Jedi class, `exclusion` 0), then the powers of the items it wears (with
/// such a class, `exclusion` 0) and carries unworn (one per power, the first
/// item). The ownership rules are the talent searches'. Whether it can pay is
/// [`talent_value`]'s question.
#[must_use]
pub fn hostile_talents(world: &World, member: EntityId) -> Vec<TalentUse> {
    talents_of(world, member, true)
}

/// (Phase 3) The talents `member` may use now whose power is not hostile
/// (`hostilesetting` not 1: heals, buffs, packs), in the order and by the
/// ownership rules of [`hostile_talents`].
#[must_use]
pub fn friendly_talents(world: &World, member: EntityId) -> Vec<TalentUse> {
    talents_of(world, member, false)
}

fn talents_of(world: &World, member: EntityId, want_hostile: bool) -> Vec<TalentUse> {
    let wanted = |spell: i32| {
        world
            .power(spell)
            .is_some_and(|p| p.hostile == want_hostile)
    };
    let excluded = |spell: i32| {
        world
            .talent_meta(TalentKind::Spell, spell)
            .is_none_or(|m| m.exclusion != 0)
    };
    let mut out: Vec<TalentUse> = Vec::new();
    let powers = world
        .sheet(member)
        .map(|s| s.progression.powers.clone())
        .unwrap_or_default();
    // (ADR-0028 amendment 9) A power the member's gear refuses is never chosen.
    let gear_ok = |spell: i32| world.equipment_refusal_for(member, spell).is_none();
    for spell in powers {
        if wanted(spell)
            && gear_ok(spell)
            && !out.iter().any(|t| t.spell == spell && t.item.is_none())
        {
            out.push(TalentUse {
                spell,
                item: None,
                special: false,
            });
        }
    }
    let owner = world.has_non_jedi_class(member);
    if owner {
        for spell in world.special_abilities(member) {
            if wanted(spell)
                && !excluded(spell)
                && gear_ok(spell)
                && !out.iter().any(|t| t.spell == spell && t.item.is_none())
            {
                out.push(TalentUse {
                    spell,
                    item: None,
                    special: true,
                });
            }
        }
    }
    for t in world.item_talents(member) {
        if !wanted(t.spell) || (t.worn && (!owner || excluded(t.spell))) {
            continue;
        }
        // (Decision 12) A carried grenade is the player's alone.
        if !t.worn && kept_for_player(world, member, t.spell, Some(t.item)) {
            continue;
        }
        if out.iter().any(|u| u.spell == t.spell && u.item.is_some()) {
            continue;
        }
        out.push(TalentUse {
            spell: t.spell,
            item: Some(t.item),
            special: false,
        });
    }
    out
}

/// The targets `member`'s talents are weighed against: `first` (the
/// script's), then the living hostile creatures the member sees, nearest
/// first (ties by id), at most [`MAX_TALENT_TARGETS`] in all.
#[must_use]
pub fn talent_targets(world: &World, member: EntityId, first: EntityId) -> Vec<EntityId> {
    let mut seen: Vec<(i128, EntityId)> = world
        .perceiver(member)
        .map(|p| p.seen.iter().copied().collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .filter(|t| *t != first && tactician_decides_for(world, member, *t))
        .filter(|t| !super::support::engagement_refuses(world, member, *t))
        .filter_map(|t| distance_sq(world, member, t).map(|d| (d, t)))
        .collect();
    seen.sort_unstable();
    let mut out = vec![first];
    out.extend(
        seen.into_iter()
            .map(|(_, t)| t)
            .take(MAX_TALENT_TARGETS.saturating_sub(1)),
    );
    out
}

/// The target a talent search of `member` is weighed against: what it
/// attacks now, else the nearest living hostile it sees (ties by id); `None`
/// when the tactician does not decide for it ([`decides_for`]).
#[must_use]
pub fn query_target(world: &World, member: EntityId) -> Option<EntityId> {
    if let Some(t) = world.attempted_attack_target(member)
        && tactician_decides_for(world, member, t)
    {
        return Some(t);
    }
    let mut seen: Vec<(i128, EntityId)> = world
        .perceiver(member)?
        .seen
        .iter()
        .copied()
        .filter(|t| tactician_decides_for(world, member, *t))
        .filter(|t| !super::support::engagement_refuses(world, member, *t))
        .filter_map(|t| distance_sq(world, member, t).map(|d| (d, t)))
        .collect();
    seen.sort_unstable();
    seen.first().map(|(_, t)| *t)
}

/// How much more than `score` a talent must be worth to replace it:
/// [`TALENT_MARGIN_PERCENT`] of it, at least [`TALENT_MARGIN_MILLI`].
#[must_use]
pub fn margin_over(score: i64) -> i64 {
    score.saturating_add((score.max(0) * TALENT_MARGIN_PERCENT / 100).max(TALENT_MARGIN_MILLI))
}

/// [`talent_value`] with the world's profile store and this tick's probe
/// budget (at most [`MAX_PROBE_RUNS_PER_TICK`] copies of the world a tick;
/// counted in `AiStats::tactics_talent_values` and `tactics_probe_runs`).
pub fn talent_value_stored(
    world: &mut World,
    member: EntityId,
    talent: TalentUse,
    target: EntityId,
) -> Option<i64> {
    world.ai.stats.tactics_talent_values += 1;
    with_store(world, |w, src| {
        talent_value_in(w, member, talent, target, src)
    })
}

/// The best hostile talent of `member` against `targets` and its value:
/// [`hostile_talents`] in their order, the targets in theirs, a pair
/// replacing the best so far only when worth strictly more.
pub fn best_talent(
    world: &mut World,
    member: EntityId,
    targets: &[EntityId],
) -> Option<(TalentUse, EntityId, i64)> {
    let mut best: Option<(TalentUse, EntityId, i64)> = None;
    for talent in hostile_talents(world, member) {
        for target in targets {
            if let Some(v) = talent_value_stored(world, member, talent, *target)
                && best.is_none_or(|b| v > b.2)
            {
                best = Some((talent, *target, v));
            }
        }
    }
    best
}

/// The talent and target that should replace `member`'s script attack on
/// `target` with `mode` (ADR-0056 phase 2): the [`best_talent`] over
/// [`talent_targets`] when it is worth more than [`margin_over`] the
/// attack's [`mode_score`]. The target may change only to a talent's
/// target; an attack keeps the script's.
pub fn talent_instead(
    world: &mut World,
    member: EntityId,
    target: EntityId,
    mode: Option<ModeUse>,
) -> Option<(TalentUse, EntityId)> {
    let targets = talent_targets(world, member, target);
    let (talent, at, value) = best_talent(world, member, &targets)?;
    let attack = mode_score(world, member, target, mode);
    (value > margin_over(attack)).then_some((talent, at))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::resolve::HIT_WEIGHT_SCALE;

    fn odds(hit_weight: u32, critical_weight: u32, damage: (i32, i32), crit: (i32, i32)) -> Odds {
        Odds {
            hit_percent: 0,
            needed_roll: 0,
            critical_percent: 0,
            damage,
            critical_damage: crit,
            hit_weight,
            critical_weight,
        }
    }

    /// (ADR-0056 amendment 3) A profile key of a save made before the probe
    /// revision reads as revision 0 and writes the bytes it was read from.
    #[test]
    fn a_profile_key_from_before_the_probe_revision_writes_as_it_was_read() {
        let mut key = ProfileKey {
            member: EntityId::new(2, 0),
            spell: 64,
            via: TalentVia::Item,
            caster: CasterStamp {
                dc: 10,
                levels: 18,
                force_level: 0,
                cost: 0,
            },
            target: TargetClass {
                race: 6,
                subrace: 0,
                immunities: 0,
                defences: Vec::new(),
            },
            hurt: true,
            ally: false,
            probe: 0,
        };
        let old = serde_json::to_string(&key).expect("encodes");
        assert!(!old.contains("probe"), "{old}");
        let back: ProfileKey = serde_json::from_str(&old).expect("reads");
        assert_eq!(back, key);
        assert_eq!(serde_json::to_string(&back).expect("encodes"), old);
        // One made now is another key and says so.
        key.probe = PROBE_REVISION;
        let new = serde_json::to_string(&key).expect("encodes");
        assert!(new.contains("probe"), "{new}");
        assert_ne!(back, key);
    }

    #[test]
    fn a_sure_hit_is_worth_its_mean_damage() {
        // Always hits, never crits: 1d8 (1..8) is 4.5 on average.
        let o = odds(HIT_WEIGHT_SCALE, 0, (1, 8), (2, 16));
        assert_eq!(expected_damage_milli(&o), 4_500);
    }

    #[test]
    fn half_the_hits_are_worth_half() {
        let o = odds(HIT_WEIGHT_SCALE / 2, 0, (2, 12), (4, 24));
        assert_eq!(expected_damage_milli(&o), 3_500);
    }

    #[test]
    fn a_critical_adds_its_extra_damage_at_its_chance() {
        // Always hits (mean 4.5); a confirmed critical 10% of the time adds
        // 9 - 4.5 = 4.5 more: 4.5 + 0.45 = 4.95.
        let o = odds(
            HIT_WEIGHT_SCALE,
            CRITICAL_WEIGHT_SCALE / 10,
            (1, 8),
            (2, 16),
        );
        assert_eq!(expected_damage_milli(&o), 4_950);
    }

    #[test]
    fn a_miss_is_worth_nothing_and_negative_damage_counts_as_none() {
        assert_eq!(expected_damage_milli(&odds(0, 0, (1, 8), (2, 16))), 0);
        let o = odds(HIT_WEIGHT_SCALE, 0, (-5, -1), (-5, -1));
        assert_eq!(expected_damage_milli(&o), 0);
    }

    #[test]
    fn the_odds_carry_exact_weights_that_round_to_the_percentages() {
        use crate::combat::weapon::WeaponProfile;
        use crate::effects::rules::AttackEffects;
        let weapon = WeaponProfile::unarmed(1);
        let bonus = [Modifier {
            source: ModifierSource::BaseAttackBonus,
            value: 5,
        }];
        let defence = [Modifier {
            source: ModifierSource::DefenceBase,
            value: 15,
        }];
        let o = resolve::odds_full(
            &weapon,
            &bonus,
            &defence,
            &[],
            &AttackEffects::default(),
            &[],
            &[],
        );
        // Hits on 10 or more: 11 faces of 20.
        assert_eq!(o.hit_weight, 11 * 100);
        assert_eq!(o.hit_percent, (o.hit_weight + D20 / 2) / D20);
        assert_eq!(
            o.critical_percent,
            (o.critical_weight * 100 + CRITICAL_WEIGHT_SCALE / 2) / CRITICAL_WEIGHT_SCALE
        );
    }

    #[test]
    fn land_odds_and_the_margin_are_whole_numbers_adr0056() {
        let odds = |save_fail_faces, removed_percent| LandOdds {
            save_fail_faces,
            removed_percent,
        };
        assert_eq!(odds(20, 0).permille(), 1000);
        assert_eq!(odds(9, 0).permille(), 450);
        assert_eq!(odds(10, 50).permille(), 250);
        assert_eq!(odds(30, 200).permille(), 0);
        assert_eq!(margin_over(10_000), 12_500);
        assert_eq!(margin_over(2_000), 3_000);
        assert_eq!(margin_over(-500), 500);
    }

    #[test]
    fn a_profile_reads_the_target_and_whether_the_caster_was_harmed_adr0056() {
        use crate::ai::probe::SaveCheck;
        use cotoroid_protocol::SaveKind;
        let (caster, target) = (EntityId::new(1, 0), EntityId::new(2, 0));
        let mut probe = TalentProbe::default();
        let hit = Touched {
            lost: 10,
            ..Touched::default()
        };
        probe.failed.insert(target, hit);
        probe.saved.insert(
            target,
            Touched {
                lost: 5,
                ..Touched::default()
            },
        );
        let check = SaveCheck {
            save: SaveKind::Reflex,
            save_type: 0,
            dc: 15,
        };
        probe.saves.insert(target, (check, 3));
        let p = TalentProfile::from_probe(&probe, caster, target);
        assert_eq!((p.fail.lost, p.saved.lost), (10, 5));
        assert_eq!(p.save, Some(check));
        assert!(!p.harms_friends && !p.resisted && p.area.is_none());
        // The caster beside the target took the blast too.
        probe.failed.insert(caster, hit);
        probe.resisted.insert(target);
        let p = TalentProfile::from_probe(&probe, caster, target);
        assert!(p.harms_friends && p.resisted);
    }

    #[test]
    fn a_melee_fighter_is_projected_to_its_reach_of_the_victim_adr0056() {
        let p = |x, y| cotoroid_protocol::Position::new(x, y, 0);
        // 5 m off, reach 1.42 m: it stops 1.42 m short of the victim.
        assert_eq!(melee_stop(p(0, 5_000), p(0, 0), 1_420), p(0, 1_420));
        assert_eq!(melee_stop(p(3_000, 4_000), p(0, 0), 1_000), p(600, 800));
        // Already within reach, or on top: where it stands.
        assert_eq!(melee_stop(p(0, 1_000), p(0, 0), 1_420), p(0, 1_000));
        assert_eq!(melee_stop(p(7, 7), p(7, 7), 1_420), p(7, 7));
    }
}
