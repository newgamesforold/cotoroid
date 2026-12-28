// SPDX-License-Identifier: GPL-3.0-or-later

//! Combat (ADR-0022, `specs/combat.md`): the `Attack` command, the attack
//! action on the actor's queue, combat rounds, rolls, damage and death.
//!
//! # The rule in one place
//!
//! [`World::validate_attack`] is the eligibility function of the `Attack`
//! command and of an [`Affordance`](cotoroid_protocol::Affordance) whose
//! default action is `Attack`: the actor checks of ADR-0014 decision 3
//! (exists, party, leader, alive, commandable, context, locks), then the
//! target ([`World::attack_refusal`]). It reads state and never changes it.
//!
//! # The attack action (one step per tick at the front of the queue)
//!
//! Without a round in progress:
//!
//! 1. the target is gone: end `TargetGone`; dead: end `TargetDead`;
//! 2. a deferred end (a steer, a `Replace` command) or, for a player's
//!    attack, a conversation in progress, or a target that is no longer
//!    hostile: end with that reason;
//! 3. within weapon reach: **start a round** (below);
//! 4. else approach with the `Interact` approach (ADR-0020,
//!    [`World::approach_step`]), or end `Unreachable`.
//!
//! A round occupies [`ROUND_TICKS`] consecutive steps `s .. s + 179`:
//!
//! * step `s`: the actor stops and faces the target, the attack is resolved
//!   from the combat dice ([`resolve::resolve`]), `AnimationStarted` (the
//!   attack animation) and `AttackResolved` are emitted, the target's
//!   `OnPhysicalAttacked` is queued; when the round opens a new engagement
//!   for the party (the leader attacks a new target, or a member is
//!   attacked by a creature not already fighting it), the other members
//!   that already see the foe are told again
//!   ([`World::renotice_engagement`], ADR-0027 amendment 6);
//! * step `s + h`: the damage of a hit lands ([`World::apply_damage`]),
//!   where `h` is the attack animation's `hit` event from the attacker's
//!   MDL, else [`DEFAULT_HIT_TICK`];
//! * step `s + 179`: `CombatRoundEnded`, the attacker's `OnEndCombatRound`
//!   is queued; the action then ends if the target is dead or an end was
//!   deferred, and otherwise the next round starts at step `s + 180`.
//!
//! A round in progress is **committed** (ADR-0015
//! decision 3): a steer or a `Replace` command is deferred to its end
//! ([`World::clear_for_player`]; while the game is paused `apply` takes the
//! `Replace` form too and does the same, ADR-0013 amendment 2); a script's `ClearAllActions`, a
//! `MoveIntent` and the actor's death end it at once. The round clock is the
//! creature's, not the action's (ADR-0022 amendment 33): after such a cut the
//! actor's next round still waits for the old one's end; only `CancelCombat`
//! resets the clock.
//!
//! **Swing release** (ADR-0047 section 3). For the player's `Attack` only, a
//! round with a deferred end or a dead target ends at its release tick
//! ([`release_tick`]) instead of its last tick. The first tick the old round
//! would have allowed the next one is kept in
//! [`CombatState::next_round_at`], and no round starts before it, so a
//! release never gives more attacks. Walking is not gated.
//!
//! Nothing here names a module, tag or resref of the game, reads a clock or
//! iterates a hash container.

pub mod animation;
mod damage;
pub mod dice;
pub mod effectiveness;
pub mod orders;
mod preview;
pub mod ranged;
pub mod resolve;
pub mod rounds;
pub(crate) mod streams;
pub mod weapon;

use std::collections::{BTreeMap, VecDeque};

use self::dice::StreamDomain;

use cotoroid_ncs::nss::ConstValue;
use cotoroid_protocol::{
    ActionId, AttackEndReason, AttackRefusal, CancelCause, CombatReactionVisual, CommandClass,
    CommandId, CoreEvent, DefaultAction, EntityId, EntityKind, Facing, Gait, ItemId, Modifier,
    ModifierSource, PlayContext, Position, QueueMode, ReactionKind, ReactionSkippedReason,
    RejectReason, ScriptHook, ScriptObject, SteerStopReason, Tick,
};

use serde::{Deserialize, Serialize};

use crate::angle::facing_from_direction;
use crate::interact::{ApproachGoal, ApproachStep};
use crate::locomotion::{Locomotion, MoveCause};
use crate::script::{Action, EventData, Job, QueuedAction};
use crate::world::{World, movable};

pub use crate::faction::{Hostility, hostility};
pub use cotoroid_resources::GameId;
pub use orders::MAX_ORDERS;
pub use rounds::{AttackInputs, ModeUse, OffHand, mode_values};
pub use weapon::{MELEE_GAP_MM, MELEE_RANGE_MM, RANGED_RANGE_MM, WeaponProfile};

/// **Provisional** round length: 3 s, 180 ticks (reone `kRoundDuration`,
/// KotOR.js `CombatRound.ROUND_LENGTH`, xoreos `kCombatRoundLength` agree); pinned by
/// `the_round_takes_180_ticks`.
pub const ROUND_TICKS: u64 = 180;

/// What became of a script's attack (`World::queue_script_mode_attack`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScriptAttack {
    /// The attack was queued with this mode, or refused as before (nothing
    /// queued; the script's mode).
    Attack(Option<ModeUse>),
    /// (ADR-0056 phase 2) The party tactician queued a hostile talent in its
    /// place.
    Talent,
}

/// How long after its due tick a typed part of a hit that never landed is kept.
const TYPED_HIT_GRACE_TICKS: u64 = ROUND_TICKS * 4;

/// How many ticks before a bolt arrives the defender's deflection
/// pose starts: 6 ticks, 100 ms at 60 Hz, inside the original's 110 ms threshold.
pub(crate) const DEFLECT_LEAD_TICKS: u64 = 6;

/// **Provisional** offset of the damage in a round when the attack
/// animation has no `hit` event: half a round (reone applies the result at
/// `0.5 * kRoundDuration`; KotOR.js uses the animation's `Hit` event, else
/// 0.5 s).
pub const DEFAULT_HIT_TICK: u64 = 90;

/// **Provisional** moment at which the one shot of a ranged attack leaves
/// the barrel when the table gives no discharge profile for its clip
/// (`ranged::shot_ticks`): 0.5 s (reone fires the projectile 0.5 s into the
/// attack).
pub const RANGED_FIRE_TICK: u64 = 30;

/// The speed of a blaster bolt, millimetres per tick: 42 m/s (a travel delay of 23.81 ms per unit), the frontend's `BOLT_SPEED`
/// (`combat_fx.gd`), which launches each bolt so that it arrives at its
/// shot's hit tick.
pub const BOLT_SPEED_MM_PER_TICK: i64 = 700;

/// The least and most ticks a bolt's flight takes (`BOLT_MIN_TICKS`,
/// `BOLT_MAX_TICKS` in `combat_fx.gd`).
pub const BOLT_FLIGHT_TICKS: (u64, u64) = (2, 60);

/// How far apart the rounds of two melee fighters attacking each other
/// start: half a round, so that each one's swing plays while the other is
/// free to answer it with the paired reaction (ADR-0036 amendment 3). A
/// fighter whose opponent started its round against it fewer ticks ago
/// waits, at most once per engagement.
pub const DUEL_PHASE_TICKS: u64 = ROUND_TICKS / 2;

/// **Provisional** time a creature stays "in combat" after a round it took
/// part in: 8 s (reone `kDeactivateDelay`).
pub const IN_COMBAT_TICKS: u64 = 480;

/// How far an attack puts a party member that is already in combat into
/// combat again: 30 m. One that is not uses its sight range.
pub const PARTY_JOIN_RANGE_MM: i64 = 30_000;

/// How many variants of an attack clip a model can have: `a1` to `a5`
/// (the original's table chooses among five; the models have two to five of each
/// family).
pub const ATTACK_VARIANTS: u8 = 5;

/// The one variant an ordinary blaster attack plays. The `b<w>a` clips are
/// not interchangeable: `a1` is the ordinary shot and `a2`, `a3`, `a4` the
/// Rapid Shot, Sniper Shot and Power Blast modes (KotOR.js
/// `CombatRoundAction.calculateAttackAnimation`; reone plays `a1` too).
/// There are no attack modes yet (ADR-0022 decision 2), so no draw.
pub const RANGED_ORDINARY_VARIANT: u8 = 1;

/// The death animation, by preference (reone `getDieAnimation`).
pub const DIE_ANIMATIONS: &[&str] = &["die", "cdie"];

/// The MDL event whose time is the moment the damage lands (KotOR.js
/// `OdysseyModelAnimation.getDamageDelay`).
pub const HIT_EVENT: &str = "hit";

/// Who queued an attack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AttackSource {
    /// The player's `Attack` command.
    Player(CommandId),
    /// A script's `ActionAttack` (`bPassive` is stored and not used).
    Script {
        /// `bPassive`.
        passive: bool,
    },
    /// (ADR-0030) The player's `Bash` command: an attack on a locked door
    /// or container.
    Bash(CommandId),
}

/// An end decided during a committed round, applied when it ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Deferred {
    /// A steer: it takes effect when the round ends.
    Steer {
        /// The steer's heading.
        heading: Facing,
        /// Its gait.
        gait: Gait,
    },
    /// A `Replace` command: the new action, queued behind, takes over.
    Replaced,
}

/// (66a) The damage of one more attack of a round, still to land.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingHit {
    /// When it lands.
    pub hit_tick: u64,
    /// Amount and type; `None` for a miss or once it has landed.
    pub pending: Option<(i32, i32)>,
    /// The off hand's attack: the item in the left hand is the
    /// source of its on-hit properties. Left out while false (every attack
    /// before, and the main hand's).
    #[serde(default, skip_serializing_if = "is_false")]
    pub off_hand: bool,
    /// The hand of the shot that carries this attack, from
    /// its profile's hand mask: the blow is attributed to that hand's weapon.
    /// Left out when the profile has no mask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot_off_hand: Option<bool>,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_false(v: &bool) -> bool {
    !*v
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn stat_is_zero(v: &u64) -> bool {
    *v == 0
}

/// A combat round in progress.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoundState {
    /// The round of this action, from 1.
    pub index: u32,
    /// Its first tick.
    pub start: u64,
    /// When the damage lands.
    pub hit_tick: u64,
    /// Its last tick.
    pub end_tick: u64,
    /// End of the selected attack clip; older rounds without it stay visually busy.
    #[serde(default)]
    pub visual_end_tick: Option<u64>,
    /// The damage still to land: amount and type.
    pub pending: Option<(i32, i32)>,
    /// The hand of the shot that carries the first attack
    /// (as [`PendingHit::shot_off_hand`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot_off_hand: Option<bool>,
    /// (66a, ADR-0022 amendment 12) The round's other attacks (a mode's
    /// or an effect's extra attacks, the off hand), in resolution order;
    /// `hit_tick` and `pending` above are the first attack's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra: Vec<PendingHit>,
    /// (66a) The attack mode of this round.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ModeUse>,
}

impl RoundState {
    /// The last tick at which one of the round's attacks lands.
    #[must_use]
    pub fn last_hit_tick(&self) -> u64 {
        self.extra
            .iter()
            .map(|h| h.hit_tick)
            .fold(self.hit_tick, u64::max)
    }
}

/// (ADR-0047 section 3) When a round with a living target releases its
/// attacker: the end of the clip or the round's last tick, whichever comes
/// first, once all of the round's hits have landed. A round with no clip end
/// releases at its last tick.
#[must_use]
pub fn release_tick(round: &RoundState) -> u64 {
    round.visual_end_tick.map_or(round.end_tick, |clip| {
        clip.max(round.last_hit_tick()).min(round.end_tick)
    })
}

fn no_count(n: &u64) -> bool {
    *n == 0
}

/// How long a foe stands that other creatures keep off its target before it
/// approaches again: 60 ticks, one second (ADR-0015 amendment 33). **Provisional**: the research gives no time.
pub const HELD_RETRY_TICKS: u64 = 60;

/// An attack action on an actor's queue (saved with the queue).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttackAction {
    /// The creature attacked.
    pub target: EntityId,
    /// Who queued it.
    pub source: AttackSource,
    /// The approach point of the path last planned.
    pub approach: Option<Position>,
    /// Paths planned since the last round (an approach may plan
    /// [`crate::interact::MAX_APPROACH_PLANS`]).
    pub plans: u32,
    /// Rounds fought.
    pub rounds: u32,
    /// The round in progress.
    pub round: Option<RoundState>,
    /// An end deferred to the end of the round in progress.
    pub deferred: Option<Deferred>,
    /// (66a, ADR-0022 amendment 12) The attack mode of the next round this
    /// action starts (taken by it; later rounds are ordinary).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ModeUse>,
    /// (ADR-0047) Given as an order: unless `until_dead`, it fights one round
    /// and ends `OrderDone`, and the attack behind it resumes; with nothing
    /// behind it, it stops being an order and fights on (amendment 2).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub order: bool,
    /// (ADR-0047) An order given as a plain `Attack`: it waits for the attack
    /// in progress to end, then fights until its target is dead.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub until_dead: bool,
    /// (ADR-0030 amendment 15) A companion's bash that joined the leader's:
    /// it ends when the leader no longer bashes its object.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub joined: bool,
    /// (ADR-0015 amendment 33) Kept off its target by the creatures between:
    /// the tick it approaches again ([`HELD_RETRY_TICKS`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_until: Option<u64>,
}

impl AttackAction {
    /// A new attack on `target`.
    #[must_use]
    pub const fn new(target: EntityId, source: AttackSource) -> Self {
        Self {
            target,
            source,
            approach: None,
            plans: 0,
            rounds: 0,
            round: None,
            deferred: None,
            mode: None,
            order: false,
            until_dead: false,
            joined: false,
            held_until: None,
        }
    }

    /// The same attack with `mode` for its first round.
    #[must_use]
    pub const fn with_mode(mut self, mode: Option<ModeUse>) -> Self {
        self.mode = mode;
        self
    }
}

/// The result of a creature's last attack (`GetLastAttackResult`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AttackResultKind {
    /// `ATTACK_RESULT_HIT_SUCCESSFUL`.
    Hit,
    /// `ATTACK_RESULT_CRITICAL_HIT`.
    Critical,
    /// `ATTACK_RESULT_AUTOMATIC_HIT` (a natural 20).
    Automatic,
    /// `ATTACK_RESULT_MISS`.
    Miss,
    /// `ATTACK_RESULT_PARRIED` (8): a deflection beat the attack by 0 to 5
    /// (ADR-0022 amendment 37).
    Parried,
    /// `ATTACK_RESULT_DEFLECTED` (9): a deflection beat the attack by 6 or
    /// more.
    Deflected,
}

/// What combat knows about one creature (saved state; read by the
/// "last ..." routines).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Combatant {
    /// Who attacked it last (`GetLastAttacker`).
    pub last_attacker: Option<EntityId>,
    /// Who damaged it last (`GetLastDamager`).
    pub last_damager: Option<EntityId>,
    /// The last attacker or damager (`GetLastHostileActor`).
    pub last_hostile_actor: Option<EntityId>,
    /// Whom it attacked last (`GetLastHostileTarget`).
    pub last_target: Option<EntityId>,
    /// Who killed it (`GetLastKiller`).
    pub killer: Option<EntityId>,
    /// Its last attack's result.
    pub last_result: Option<AttackResultKind>,
    /// The last damage it took, by type (`GetDamageDealtByType`).
    pub damage_by_type: BTreeMap<i32, i32>,
    /// The total of that damage (`GetTotalDamageDealt`).
    pub total_damage: i32,
    /// In combat until this tick (`GetIsInCombat`).
    pub combat_until: Option<u64>,
    /// (ADR-0022 amendment 4) The variant number (1 to 5) of the attack
    /// clip it played last, ordinary or paired; the next one is never the
    /// same while another is available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_attack_variant: Option<u8>,
    /// The weapon item its last attack round was made with
    /// (`GetLastWeaponUsed`); `None` for an unarmed or creature-weapon round
    /// and before its first attack. A door that only a given tool opens
    /// reads it in its damage script.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_weapon: Option<ItemId>,
    /// In the fake combat state until this tick
    /// (`SetFakeCombatState`: no end). Real combat ends it. Left out of a save
    /// while none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fake_until: Option<u64>,
}

/// Combat counters (tooling; not hashed).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CombatStats {
    /// Attacks queued (commands and routines).
    pub queued: u64,
    /// Rounds started.
    pub rounds: u64,
    /// Hits, criticals and misses.
    pub hits: u64,
    /// Confirmed criticals.
    pub criticals: u64,
    /// Misses.
    pub misses: u64,
    /// Attack ends, by reason.
    pub ends: BTreeMap<String, u64>,
    /// Damage applications, and the hit points they took.
    pub damage_events: u64,
    /// Hit points lost in all.
    pub damage_applied: i64,
    /// Hits to an active-party creature whose damage the difficulty
    /// changed. Left out of a checkpoint while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub damage_difficulty_adjusted: u64,
    /// Damage prevented, by reason.
    pub prevented: BTreeMap<String, u64>,
    /// Deaths.
    pub deaths: u64,
    /// Deaths of a creature that owned or spoke in the conversation in
    /// progress (the conversation is not ended by a death).
    pub deaths_in_conversation: u64,
    /// Damage aimed at a creature with no hit-point data, or at no
    /// creature (ignored).
    pub damage_ignored: u64,
    /// Damage at a creature that was already dead (ignored).
    pub damage_to_dead: u64,
    /// Hits dropped because the target died or left before they landed.
    pub hits_dropped: u64,
    /// (ADR-0022 amendment 8) Ticks a ranged attacker stood within range of
    /// its target with no clear line, and did not fire.
    #[serde(default)]
    pub sight_blocked_ticks: u64,
    /// Steers deferred by a committed round.
    pub steers_suppressed: u64,
    /// Commands deferred by a committed round (`Replace`).
    pub replaces_deferred: u64,
    /// (ADR-0047) Orders moved to the front of a queue.
    #[serde(default)]
    pub orders_fed: u64,
    /// (ADR-0047) Rounds ended early by a swing release.
    #[serde(default)]
    pub swing_releases: u64,
    /// Mode stuns (and the power modes' knockdowns) applied. Left out of a checkpoint while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub mode_stun_applied: u64,
    /// Mode stuns and knockdowns resisted by the save.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub mode_stun_resisted: u64,
    /// Mode stuns and knockdowns not asked: the target was immune.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub mode_stun_immune: u64,
    /// (ADR-0047) Ticks in reach waiting for a released round's old end.
    #[serde(default)]
    pub round_gate_waits: u64,
    /// (ADR-0022 amendment 33) Rounds cut by a cleared queue, whose old end
    /// still paces the actor's next round.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub rounds_cut: u64,
    /// (ADR-0056 decision 16) Attacks the controlled character started on
    /// the next foe of the current fight after its target died.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub leader_next_foe: u64,
    /// Party members put in combat by an attack on or by
    /// another member.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub party_combat_joined: u64,
    /// The party's protection during a conversation, by
    /// what it stopped: `attack_held` (ticks a party member's attack waited),
    /// `hit_withheld` (a party member's hit that did not land),
    /// `damage_shielded` (damage to a party member taken away). Its hit
    /// reactions are skipped as `Staged`. Left out of a checkpoint while
    /// empty.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub conversation_party: BTreeMap<String, u64>,
    /// Hooks queued, by hook.
    pub hooks: BTreeMap<String, u64>,
    /// Rounds whose attack animation the model did not have (one second
    /// was used for its length; the damage at [`DEFAULT_HIT_TICK`]).
    pub animation_unavailable: u64,
    /// Rounds whose damage tick came from the model's `hit` event.
    pub hit_from_event: u64,
    /// Class lists the rules could not give a base attack bonus or a
    /// class defence for (0 was used).
    pub rules_unavailable: u64,
    /// `ActionAttack` calls with `bPassive` set (stored, not used).
    pub passive_attacks: u64,
    /// `ActionAttack` refused (a dead owner, not commandable, an invalid
    /// target).
    pub script_attacks_refused: u64,
    /// `ApplyEffectToObject` calls by effect constructor.
    pub effects_applied: BTreeMap<String, u64>,
    /// `ApplyEffectToObject` calls whose effect is not built,
    /// by constructor.
    pub effects_unmodelled: BTreeMap<String, u64>,
    /// `EffectDeath` refused by a plot or minimum-one-hit-point flag.
    pub deaths_prevented: u64,
    /// (ADR-0036 amendment 1) Defender reactions by origin and outcome:
    /// `<origin>:started`, `<origin>:delayed` (waits for the hit) or
    /// `<origin>:skipped_<reason>`, with the origin `combat`, `cutscene` or
    /// `power`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub reactions: BTreeMap<String, u64>,
    /// (ADR-0036 amendment 3) Ticks a fighter in reach waited so that its
    /// round starts half a round after its opponent's.
    #[serde(default)]
    pub duel_phase_waits: u64,
    /// (ADR-0015 amendment 33) Attacks kept for another approach because
    /// creatures held the walk.
    #[serde(default, skip_serializing_if = "no_count")]
    pub held_retries: u64,
    /// Rounds that played a paired `c<w>a<k>` clip.
    #[serde(default)]
    pub paired_rounds: u64,
    /// (66a) Attacks resolved (one per attack, several per round).
    #[serde(default)]
    pub attacks: u64,
    /// (69j) Admitted attacks a ranged round did not roll because its
    /// discharge profile had no shot left for them.
    #[serde(default)]
    pub uncarried_attacks: u64,
    /// (66a) Off-hand attacks among them.
    #[serde(default)]
    pub off_hand_attacks: u64,
    /// (66a) Extra attacks of a mode among them.
    #[serde(default)]
    pub mode_extra_attacks: u64,
    /// (66a) Rounds fought with a mode, by mode and rank.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub mode_rounds: BTreeMap<String, u64>,
    /// (66a) Modes dropped at a round's start because the weapon no longer
    /// fits them.
    #[serde(default)]
    pub modes_dropped: u64,
    /// (66a) Initiative contests.
    #[serde(default)]
    pub initiative_contests: u64,
    /// (66a) Ticks a fighter held for losing an initiative contest.
    #[serde(default)]
    pub initiative_holds: u64,
    /// (66a) Mode rounds whose mode clip the model had.
    #[serde(default)]
    pub mode_clips: u64,
}

/// (ADR-0036) A scheduled combat defender reaction waiting for impact tick.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PendingReaction {
    /// Defender receiving the reaction.
    pub entity: EntityId,
    /// Reaction clip name.
    pub clip: String,
    /// Authoritative simulation tick when playback begins.
    pub start_tick: Tick,
    /// Reaction duration in simulation ticks.
    pub ticks: u64,
}

/// Where a defender reaction comes from (ADR-0036 amendment 1); it names the
/// counters of [`CombatStats::reactions`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReactionOrigin {
    /// A combat round.
    Combat,
    /// A scripted attack (`CutsceneAttack`).
    Cutscene,
    /// The impact of a Force power or a grenade.
    Power,
}

impl ReactionOrigin {
    const fn name(self) -> &'static str {
        match self {
            Self::Combat => "combat",
            Self::Cutscene => "cutscene",
            Self::Power => "power",
        }
    }
}

/// A reaction chosen and booked by [`World::schedule_reaction`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ScheduledReaction {
    /// The clip.
    pub(crate) clip: String,
    /// Damage, dodge or parry.
    pub(crate) kind: ReactionKind,
    /// The tick it starts (the current tick when it starts at once).
    pub(crate) start_tick: Tick,
    /// Its length in ticks.
    pub(crate) ticks: u64,
}

/// A clip chosen for a reaction, before it is booked.
struct Chosen {
    clip: String,
    kind: ReactionKind,
    reason: animation::SelectionReason,
    ticks: u64,
}

/// The combat part of a world.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CombatState {
    /// The combat dice (one seeded stream).
    pub dice: dice::CombatDice,
    /// (ADR-0022 amendment 4) The attack-variant stream, apart from the
    /// dice.
    pub variants: dice::VariantStream,
    /// Per creature.
    pub combatants: BTreeMap<EntityId, Combatant>,
    /// Weapon profiles tests installed.
    pub test_weapons: BTreeMap<EntityId, WeaponProfile>,
    /// Counters (not hashed).
    #[serde(skip)] // ADR-0059: in the debug section
    pub stats: CombatStats,
    /// (ADR-0036) The combat animation catalog mapping attacks to defender reactions.
    #[serde(skip, default)]
    pub animation_catalog: animation::CombatAnimationCatalog,
    /// (ADR-0036) Active reaction reservations per defender entity (mapping to reservation end tick).
    #[serde(default)]
    pub active_reactions: BTreeMap<EntityId, Tick>,
    /// (ADR-0036) Pending reactions waiting for their start tick.
    #[serde(default)]
    pub pending_reactions: Vec<PendingReaction>,
    /// (ADR-0047) The player's orders, per creature, next first.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub orders: BTreeMap<EntityId, VecDeque<QueuedAction>>,
    /// (ADR-0047) After a swing release, or a round cut by a cleared queue
    /// (ADR-0022 amendment 33): the first tick the actor's next round may
    /// start (the tick after the old round's last tick).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub next_round_at: BTreeMap<EntityId, u64>,
    /// (ADR-0047) The first tick the actor may use its next free item while
    /// in combat.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub next_free_item_at: BTreeMap<EntityId, u64>,
    /// (66a) Off hands tests installed (not content).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub test_off_hands: BTreeMap<EntityId, OffHand>,
    /// (66a) Initiative d20s tests forced (not content).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub test_initiative: BTreeMap<EntityId, u32>,
    /// The parts of a hit still to land that are of another
    /// damage type than the weapon's, until the hit lands.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub typed_hits: Vec<TypedHit>,
}

/// The typed parts of one attack's damage, kept from the
/// roll to the landing (melee and ranged alike; the amount that travels is the
/// whole total and these parts are taken out of it when it lands).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TypedHit {
    /// The attacker.
    pub actor: EntityId,
    /// The attack action.
    pub action: cotoroid_protocol::ActionId,
    /// Struck by the off hand.
    pub off_hand: bool,
    /// The tick the hit is due.
    pub due: u64,
    /// Damage type and amount of each part.
    pub parts: Vec<(i32, i32)>,
}

impl CombatState {
    /// The combat state of a world seeded with `seed`.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self {
            dice: dice::CombatDice::new(seed),
            variants: dice::VariantStream::new(seed),
            combatants: BTreeMap::new(),
            test_weapons: BTreeMap::new(),
            stats: CombatStats::default(),
            animation_catalog: animation::CombatAnimationCatalog::default(),
            active_reactions: BTreeMap::new(),
            pending_reactions: Vec::new(),
            orders: BTreeMap::new(),
            next_round_at: BTreeMap::new(),
            next_free_item_at: BTreeMap::new(),
            test_off_hands: BTreeMap::new(),
            test_initiative: BTreeMap::new(),
            typed_hits: Vec::new(),
        }
    }

    /// Takes the typed parts of the hit of `actor`'s `action` (the off hand's
    /// or not) that is due by `now`, the earliest first; none when it has none.
    pub fn take_typed(
        &mut self,
        actor: EntityId,
        action: cotoroid_protocol::ActionId,
        off_hand: bool,
        now: u64,
    ) -> Vec<(i32, i32)> {
        self.typed_hits
            .iter()
            .position(|t| {
                t.actor == actor && t.action == action && t.off_hand == off_hand && t.due <= now
            })
            .map(|i| self.typed_hits.remove(i).parts)
            .unwrap_or_default()
    }

    /// Drops typed parts whose hit can no longer land (a round cancelled).
    pub fn prune_typed(&mut self, now: u64) {
        self.typed_hits
            .retain(|t| t.due.saturating_add(TYPED_HIT_GRACE_TICKS) >= now);
    }

    /// Cancels active reaction reservations and pending reactions for `entity`.
    pub fn cancel_reactions_for(&mut self, entity: EntityId) {
        self.active_reactions.remove(&entity);
        self.pending_reactions.retain(|p| p.entity != entity);
    }

    /// Whether `entity` currently has an active or pending reaction reservation at `current_tick`.
    #[must_use]
    pub fn is_reaction_slot_busy(&self, entity: EntityId, current_tick: Tick) -> bool {
        self.active_reactions
            .get(&entity)
            .is_some_and(|&end_tick| current_tick < end_tick)
    }
}

/// A validated `Attack` command (phase 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AttackPlan {
    pub(crate) actor: EntityId,
    pub(crate) target: EntityId,
    pub(crate) queue: QueueMode,
    /// Given when the result is emitted.
    pub(crate) action: ActionId,
    /// (66a) The mode of the first round (`ModeAttack`).
    pub(crate) mode: Option<ModeUse>,
}

fn bump(map: &mut BTreeMap<String, u64>, key: &str) {
    *map.entry(key.to_owned()).or_insert(0) += 1;
}

/// A stable name of an attack refusal.
#[must_use]
pub const fn refusal_name(r: AttackRefusal) -> &'static str {
    match r {
        AttackRefusal::SelfTarget => "self_target",
        AttackRefusal::NotACreature => "not_a_creature",
        AttackRefusal::Dead => "dead",
        AttackRefusal::NotHostile => "not_hostile",
        AttackRefusal::ModeUnavailable => "mode_unavailable",
        _ => "other",
    }
}

/// A stable name of a cancel cause.
#[must_use]
pub const fn cancel_name(c: CancelCause) -> &'static str {
    match c {
        CancelCause::Steer => "steer",
        CancelCause::MoveIntent => "move_intent",
        CancelCause::ClearAllActions => "clear_all_actions",
        CancelCause::Replaced => "replaced",
        CancelCause::Conversation => "conversation",
        CancelCause::Death => "death",
        _ => "other",
    }
}

/// A stable name of an attack end.
#[must_use]
pub fn end_name(r: AttackEndReason) -> String {
    match r {
        AttackEndReason::TargetDead => "target_dead".into(),
        AttackEndReason::TargetGone => "target_gone".into(),
        AttackEndReason::Unreachable => "unreachable".into(),
        AttackEndReason::ActorDead => "actor_dead".into(),
        AttackEndReason::NotHostile => "not_hostile".into(),
        AttackEndReason::NoLongerBashable => "no_longer_bashable".into(),
        AttackEndReason::OrderDone => "order_done".into(),
        AttackEndReason::Cancelled(c) => format!("cancelled:{}", cancel_name(c)),
        _ => "other".into(),
    }
}

/// A stable name of a combat hook.
#[must_use]
pub const fn hook_name(h: ScriptHook) -> &'static str {
    match h {
        ScriptHook::Attacked => "attacked",
        ScriptHook::Damaged => "damaged",
        ScriptHook::Death => "death",
        ScriptHook::EndRound => "end_round",
        _ => "other",
    }
}

/// Whether entities of this kind fight (creatures and the player).
#[must_use]
pub const fn fights(kind: EntityKind) -> bool {
    matches!(
        kind,
        EntityKind::Creature | EntityKind::Player | EntityKind::Generic
    )
}

fn ground_sq(a: Position, b: Position) -> i128 {
    let dx = i128::from(a.x_mm) - i128::from(b.x_mm);
    let dy = i128::from(a.y_mm) - i128::from(b.y_mm);
    dx * dx + dy * dy
}

/// Whether `a` is within `range` millimetres of ground distance of `b`.
#[must_use]
pub fn within(a: Position, b: Position, range: i64) -> bool {
    let r = i128::from(range.max(0));
    ground_sq(a, b) <= r * r
}

impl World {
    /// An integer constant of the profile's `nwscript.nss`, or `fallback`
    /// (the value both profiles carry) when scripts are off or the registry
    /// lacks it.
    pub(crate) fn script_constant(&self, name: &str, fallback: i32) -> i32 {
        self.script
            .as_ref()
            .and_then(|s| match s.engine.registry().resolve_const(name) {
                Some(ConstValue::Int(v)) => Some(*v),
                _ => None,
            })
            .unwrap_or(fallback)
    }

    /// Whether `id` is a dead creature (its sheet has hit-point data and
    /// none left, ADR-0019 decision 8).
    #[must_use]
    pub fn is_dead(&self, id: EntityId) -> bool {
        self.sheet(id)
            .is_some_and(crate::creature::CreatureSheet::is_dead)
    }

    /// Combat counters (not hashed).
    #[must_use]
    pub fn combat_stats(&self) -> &CombatStats {
        &self.combat.stats
    }

    /// (ADR-0036) Sets the combat animation catalog.
    pub fn set_combat_animation_catalog(&mut self, catalog: animation::CombatAnimationCatalog) {
        self.combat.animation_catalog = catalog;
    }

    /// (ADR-0036) Test helper to set locomotion of an entity directly.
    pub fn set_locomotion_for_test(&mut self, entity: EntityId, locomotion: Locomotion) {
        if let Some(e) = self.entities.get_mut(&entity) {
            e.locomotion = locomotion;
        }
    }

    /// (ADR-0036) Test helper to set the last target of a combatant.
    pub fn set_combatant_last_target_for_test(&mut self, entity: EntityId, target: EntityId) {
        self.combatant_mut(entity).last_target = Some(target);
    }

    /// (ADR-0036) Whether `entity`'s reaction slot is currently reserved.
    #[must_use]
    pub fn is_reaction_slot_busy(&self, entity: EntityId) -> bool {
        self.combat.is_reaction_slot_busy(entity, self.tick())
    }

    /// (ADR-0036) Test helper to queue an active scripted animation.
    pub fn queue_animate_for_test(&mut self, actor: EntityId) {
        if let Some(s) = self.script.as_deref_mut()
            && let Some(o) = s.objects.get_mut(&actor)
        {
            o.actions.push_back(QueuedAction {
                id: cotoroid_protocol::ActionId(50),
                action: Action::Animate {
                    animation: 1,
                    speed_milli: 1000,
                    duration_ticks: 60,
                    ticks_left: Some(60),
                },
                started: true,
                user: false,
            });
        }
    }

    /// (ADR-0036) Test helper to queue a reciprocal attack action for paired melee tests.
    pub fn queue_reciprocal_attack_for_test(&mut self, actor: EntityId, target: EntityId) {
        if let Some(s) = self.script.as_deref_mut()
            && let Some(o) = s.objects.get_mut(&actor)
        {
            o.actions.push_back(QueuedAction {
                id: cotoroid_protocol::ActionId(100),
                action: Action::Attack(AttackAction::new(
                    target,
                    AttackSource::Script { passive: false },
                )),
                started: false,
                user: false,
            });
        }
    }

    /// What combat knows about `id`.
    #[must_use]
    pub fn combatant(&self, id: EntityId) -> Option<&Combatant> {
        self.combat.combatants.get(&id)
    }

    /// Every combatant in handle order (the combat part of the saved
    /// state).
    #[must_use]
    pub fn combatants(&self) -> Vec<(EntityId, Combatant)> {
        self.combat
            .combatants
            .iter()
            .map(|(id, c)| (*id, c.clone()))
            .collect()
    }

    /// Queues forced faces for the combat dice, used before the seeded
    /// stream (tests of a hit, a miss, a critical; content never reaches
    /// it).
    #[doc(hidden)]
    pub fn force_combat_rolls(&mut self, faces: &[u32]) {
        self.combat.dice.force(faces.iter().copied());
    }

    /// Combat dice drawn so far.
    #[must_use]
    pub fn combat_draws(&self) -> u64 {
        self.combat.dice.draws()
    }

    /// Tests: draws one combat die of `sides` faces and one attack-variant
    /// choice among `choices`, so a test can move both streams and read
    /// them back with [`Self::combat_stream_positions`].
    #[doc(hidden)]
    pub fn test_draw_combat_streams(&mut self, sides: u32, choices: usize) -> (u32, usize) {
        (
            self.combat.dice.roll(sides),
            self.combat.variants.pick(choices),
        )
    }

    /// Tests: the word positions of the combat dice and of the attack-variant
    /// stream (what a save stores to resume them).
    #[doc(hidden)]
    #[must_use]
    pub fn combat_stream_positions(&self) -> (u128, u128) {
        (
            self.combat.dice.word_position(),
            self.combat.variants.word_position(),
        )
    }

    /// Draws made on the attack-variant stream so far (ADR-0022 amendment 4).
    #[must_use]
    pub fn attack_variant_draws(&self) -> u64 {
        self.combat.variants.draws()
    }

    pub(crate) fn combatant_mut(&mut self, id: EntityId) -> &mut Combatant {
        self.perception.discovered.insert(id);
        self.combat.combatants.entry(id).or_default()
    }

    /// Whether `id` is in combat now (`GetIsInCombat`): it took part in a
    /// round that ended less than [`IN_COMBAT_TICKS`] ago, or one is in
    /// progress.
    #[must_use]
    pub fn in_combat(&self, id: EntityId) -> bool {
        let now = self.tick().0;
        self.combatant(id)
            .and_then(|c| c.combat_until)
            .is_some_and(|until| now <= until)
            && !self.is_dead(id)
    }

    /// Whether `id` is in the fake combat state a script put it in and not in
    /// real combat: only `GetIsInCombat` and the pose the
    /// frontend draws count it.
    #[must_use]
    pub fn in_fake_combat(&self, id: EntityId) -> bool {
        let now = self.tick().0;
        self.combatant(id)
            .and_then(|c| c.fake_until)
            .is_some_and(|until| now <= until)
            && !self.in_combat(id)
            && !self.is_dead(id)
    }

    /// `SetFakeCombatState`: on until `until`, or off. One
    /// in real combat stays in it.
    pub(crate) fn set_fake_combat(&mut self, id: EntityId, until: Option<u64>) {
        if !self.in_combat(id) {
            self.combatant_mut(id).fake_until = until;
        }
    }

    /// **Test-only.** Puts `id` in combat until the end of time (what a round
    /// in progress does for [`World::in_combat`]).
    /// Sets the tick before which `id`'s next round cannot start, and reads it
    /// back: the creature's round clock, for tests.
    #[doc(hidden)]
    pub fn test_set_round_clock(&mut self, id: EntityId, until: u64) {
        self.combat.next_round_at.insert(id, until);
    }

    /// The creature's round clock (see [`Self::test_set_round_clock`]).
    #[doc(hidden)]
    #[must_use]
    pub fn test_round_clock(&self, id: EntityId) -> Option<u64> {
        self.combat.next_round_at.get(&id).copied()
    }

    #[doc(hidden)]
    pub fn force_in_combat(&mut self, id: EntityId) {
        self.combatant_mut(id).combat_until = Some(u64::MAX);
    }

    /// (ADR-0031) The equipped weapon model resref for `entity` in `slot`, if any.
    #[must_use]
    pub fn equipped_weapon_model(&self, entity: EntityId, slot: u8) -> Option<String> {
        let e = self.entities.get(&entity)?;
        if !matches!(e.kind, EntityKind::Creature | EntityKind::Player) {
            return None;
        }
        let item_id = self.items.store.equipped(entity, slot)?;
        self.item_model_resref(item_id)
    }

    /// (Inventory preview) The model resref `item` would show on `entity`'s head if it
    /// were in the head slot: the answer [`World::equipped_weapon_model`] gives for the
    /// head slot, for a chosen item (`None`: nothing worn). Pure; nothing is equipped.
    #[must_use]
    pub fn head_gear_model_with(&self, entity: EntityId, item: Option<ItemId>) -> Option<String> {
        let e = self.entities.get(&entity)?;
        if !matches!(e.kind, EntityKind::Creature | EntityKind::Player) {
            return None;
        }
        self.item_model_resref(item?)
    }

    /// (Inventory preview) The model resref `item` would show in `entity`'s hand if it were
    /// wielded: the same answer [`World::equipped_weapon_model`] gives for a held slot.
    #[must_use]
    pub fn held_model_with(&self, entity: EntityId, item: ItemId) -> Option<String> {
        self.head_gear_model_with(entity, Some(item))
    }

    /// `itemclass` + `_NNN` of the item's model variation, if its base item has a class.
    pub(crate) fn item_model_resref(&self, item_id: ItemId) -> Option<String> {
        let item = self.items.store.get(item_id)?;
        let row = self.items.stat.table.get(item.base_item);
        let rules_row = self.rules.as_ref().and_then(|r| {
            r.base_items.get(cotoroid_rules::BaseItemId(
                u32::try_from(item.base_item).ok()?,
            ))
        });
        let item_class = row
            .and_then(|r| r.item_class.as_deref())
            .or_else(|| rules_row.and_then(|r| r.item_class.as_deref()))?;
        let trimmed = item_class.trim();
        if trimmed.is_empty() || trimmed == "****" {
            return None;
        }
        Some(format!(
            "{}_{:03}",
            trimmed.to_ascii_lowercase(),
            item.model_variation.max(1)
        ))
    }

    /// (ADR-0031) Whether `entity` is a simple creature (modeltype "S" or "L") without humanoid animations.
    #[must_use]
    pub fn is_simple_creature(&self, entity: EntityId) -> bool {
        let sheet = self.sheet(entity);
        if let (Some(sheet), Some(rules)) = (sheet, self.rules.as_ref())
            && let Some(app_id) = u32::try_from(sheet.appearance)
                .ok()
                .map(cotoroid_rules::AppearanceId)
            && let Some(row) = rules.appearances.get(app_id)
            && row
                .extra
                .get("modeltype")
                .and_then(Option::as_deref)
                .is_some_and(|m| m.eq_ignore_ascii_case("s") || m.eq_ignore_ascii_case("l"))
        {
            return true;
        }
        if let Some(anims) = self
            .script
            .as_deref()
            .and_then(|s| s.animations.get(&entity))
        {
            let has_simple = anims.length("creadyr").is_some()
                || anims.length("g0a1").is_some()
                || anims.length("m0a1").is_some();
            let has_humanoid = anims.length("g8r1").is_some() || anims.length("g8a1").is_some();
            if has_simple && !has_humanoid {
                return true;
            }
        }
        false
    }

    /// (ADR-0031) Combat animation wield code (0..=9).
    #[must_use]
    pub fn combat_wield(&self, entity: EntityId) -> u8 {
        let Some(e) = self.entities.get(&entity) else {
            return 0;
        };
        if !matches!(e.kind, EntityKind::Creature | EntityKind::Player) {
            return 0;
        }
        if self.is_simple_creature(entity) {
            return 0;
        }
        let right_id = self
            .items
            .store
            .equipped(entity, crate::items::slots::RIGHT_WEAPON);
        let left_id = self
            .items
            .store
            .equipped(entity, crate::items::slots::LEFT_WEAPON);
        if let Some(rid) = right_id {
            let (weapon_wield, ranged) = self
                .items
                .store
                .get(rid)
                .map(|item| {
                    let row = self.items.stat.table.get(item.base_item);
                    let rules_row = self.rules.as_ref().and_then(|r| {
                        r.base_items.get(cotoroid_rules::BaseItemId(
                            u32::try_from(item.base_item).ok()?,
                        ))
                    });
                    let wield = row
                        .and_then(|r| r.weapon_wield)
                        .or_else(|| rules_row.and_then(|r| r.weapon_wield.map(|w| w.raw())));
                    let ranged = row
                        .map(|r| r.ranged)
                        .or_else(|| rules_row.map(|r| r.ranged))
                        .unwrap_or(false);
                    (wield, ranged)
                })
                .unwrap_or((None, false));
            if left_id.is_some() {
                if weapon_wield == Some(4) { 6 } else { 4 }
            } else {
                match weapon_wield {
                    Some(1) => 1,
                    Some(2) => 2,
                    Some(3) => 3,
                    Some(4) => 5,
                    Some(5) => 7,
                    Some(6) => 9,
                    _ => {
                        if ranged {
                            5
                        } else {
                            2
                        }
                    }
                }
            }
        } else if crate::items::slots::NATURAL_WEAPON_ORDER
            .iter()
            .any(|s| self.items.store.equipped(entity, *s).is_some())
        {
            0
        } else {
            8
        }
    }

    /// The attack action at the front of `id`'s queue, with its id.
    pub(crate) fn front_attack(&self, id: EntityId) -> Option<(ActionId, &AttackAction)> {
        let q = self.script.as_deref()?.objects.get(&id)?.actions.front()?;
        match &q.action {
            Action::Attack(a) => Some((q.id, a)),
            _ => None,
        }
    }

    /// The target `id` attacks now: the target of the attack action at the
    /// front of its queue (`GetAttemptedAttackTarget`).
    #[must_use]
    pub fn attempted_attack_target(&self, id: EntityId) -> Option<EntityId> {
        self.front_attack(id).map(|(_, a)| a.target)
    }

    /// Why `actor` may not attack `target` now (`None`: it may). The
    /// player's attack needs a hostile target; a script's does not.
    #[must_use]
    pub fn attack_refusal(
        &self,
        actor: EntityId,
        target: EntityId,
        need_hostile: bool,
    ) -> Option<AttackRefusal> {
        let kind = self.entities.get(&target).map(|e| e.kind)?;
        if actor == target {
            return Some(AttackRefusal::SelfTarget);
        }
        if !fights(kind) {
            return Some(AttackRefusal::NotACreature);
        }
        if self.is_dead(target) {
            return Some(AttackRefusal::Dead);
        }
        if need_hostile && hostility(self, actor, target) != Hostility::Hostile {
            return Some(AttackRefusal::NotHostile);
        }
        None
    }

    /// The eligibility function of `Attack` (see the module docs).
    ///
    /// # Errors
    ///
    /// The command's reject reason.
    pub fn validate_attack(&self, actor: EntityId, target: EntityId) -> Result<(), RejectReason> {
        self.check_actor(actor, true, Some(CommandClass::Interaction), true)?;
        if !self.entities.get(&actor).is_some_and(|e| movable(e.kind)) {
            return Err(RejectReason::NotMovable);
        }
        if self.script.is_none() {
            return Err(RejectReason::UnsupportedCommand);
        }
        if !self.entities.contains_key(&target) {
            return Err(RejectReason::UnknownTarget);
        }
        match self.attack_refusal(actor, target, true) {
            Some(r) => Err(RejectReason::CannotAttack(r)),
            None => Ok(()),
        }
    }

    /// (66a) The mode `actor` would use for `ModeAttack`: the highest rank
    /// of `mode` it has, with a weapon of the mode's kind.
    ///
    /// # Errors
    ///
    /// `CannotAttack(ModeUnavailable)`.
    pub fn validate_mode(
        &self,
        actor: EntityId,
        mode: cotoroid_protocol::AttackMode,
    ) -> Result<ModeUse, RejectReason> {
        self.mode_rank(actor, mode)
            .filter(|_| self.mode_fits_weapon(actor, mode))
            .ok_or(RejectReason::CannotAttack(AttackRefusal::ModeUnavailable))
    }

    /// The default action `actor` has on a creature `target`: `Attack`
    /// when the target is hostile and alive (ADR-0022), `None` otherwise
    /// (the creature's other default actions are `crate::interact`'s).
    #[must_use]
    pub fn attack_default(&self, actor: EntityId, target: EntityId) -> Option<DefaultAction> {
        let kind = self.entities.get(&target)?.kind;
        (fights(kind)
            && actor != target
            && !self.is_dead(target)
            && hostility(self, actor, target) == Hostility::Hostile)
            .then_some(DefaultAction::Attack)
    }

    /// Phase 1: an accepted `Attack`. `Replace` clears the actor's queue
    /// first, keeping a committed round to its end.
    pub(crate) fn apply_attack(&mut self, command: CommandId, plan: AttackPlan) {
        let actor = plan.actor;
        let mut attack =
            AttackAction::new(plan.target, AttackSource::Player(command)).with_mode(plan.mode);
        if plan.queue == QueueMode::Order {
            attack.order = true;
            attack.until_dead = plan.mode.is_none();
            self.combat.stats.queued += 1;
            self.push_order(actor, plan.action, Action::Attack(attack));
            return;
        }
        if plan.queue == QueueMode::Replace {
            // ADR-0047: replacing the attack keeps the orders.
            self.take_back_fed_order(actor);
            self.clear_for_player(actor, CancelCause::Replaced, SteerStopReason::Attack);
        }
        self.push_attack(actor, plan.action, attack);
    }

    pub(crate) fn push_attack(&mut self, actor: EntityId, id: ActionId, attack: AttackAction) {
        if let Some(o) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.objects.get_mut(&actor))
        {
            o.actions.push_back(QueuedAction {
                id,
                action: Action::Attack(attack),
                started: false,
                user: false,
            });
            self.combat.stats.queued += 1;
        }
    }

    /// `ActionAttack(oAttackee, bPassive)` on `owner`: refused (counted)
    /// when the owner is not a living creature, not commandable, or the
    /// target cannot be attacked by it, or is friendly to it
    /// (reputation 90 or more; neutral and hostile targets
    /// are admitted, unlike the player's attack, which needs a hostile one).
    pub(crate) fn queue_script_attack(
        &mut self,
        owner: Option<ScriptObject>,
        target: Option<EntityId>,
        passive: bool,
    ) {
        let _outcome = self.queue_script_mode_attack(owner, target, passive, None);
    }

    /// `ActionAttack` with an attack mode for its first round (a mode feat
    /// used as a talent). Returns the mode the queued attack
    /// carries: the script's, unless the party tactician (ADR-0056) decides
    /// for this companion and chose another (with Classic tactics, always the
    /// script's); or, with Smart tactics, that the tactician used a heal, a
    /// buff or a hostile talent in the attack's place (phases 2 and 3). With
    /// Smart tactics the queued attack may also have another target (phase 3,
    /// `ai::support::choose_target`). A refused attack returns the script's
    /// mode and queues nothing, as before.
    pub(crate) fn queue_script_mode_attack(
        &mut self,
        owner: Option<ScriptObject>,
        target: Option<EntityId>,
        passive: bool,
        mode: Option<ModeUse>,
    ) -> ScriptAttack {
        use ScriptAttack::Attack;
        if passive {
            self.combat.stats.passive_attacks += 1;
        }
        let (Some(ScriptObject::Entity(actor)), Some(mut target)) = (owner, target) else {
            self.combat.stats.script_attacks_refused += 1;
            return Attack(mode);
        };
        self.perception.discovered.insert(actor);
        self.perception.discovered.insert(target);
        let able = self
            .entities
            .get(&actor)
            .is_some_and(|e| fights(e.kind) && movable(e.kind))
            && !self.is_dead(actor)
            && self.attack_refusal(actor, target, false).is_none()
            && hostility(self, actor, target) != Hostility::Friendly;
        let commandable = self
            .script
            .as_deref()
            .and_then(|s| s.objects.get(&actor))
            .map(|o| o.commandable);
        match (able, commandable) {
            (true, Some(true)) => {}
            (_, Some(false)) => {
                if let Some(s) = self.script.as_deref_mut() {
                    s.stats.refused_uncommandable += 1;
                }
                return Attack(mode);
            }
            _ => {
                self.combat.stats.script_attacks_refused += 1;
                return Attack(mode);
            }
        }
        // (ADR-0056 decision 16) With companions waiting for the party, a
        // companion starts no fight with a creature the party is not fighting:
        // the nearest foe it sees that the party is fighting takes its place;
        // with none, the attack is refused and it follows again.
        if crate::ai::support::engagement_refuses(self, actor, target) {
            let Some(engaged) = crate::ai::support::engaged_foe_in_view(self, actor) else {
                self.ai.stats.engage_refused += 1;
                return Attack(mode);
            };
            self.ai.stats.engage_retargets += 1;
            target = engaged;
        }
        // (ADR-0056) Smart party tactics: the tactician makes a companion's
        // combat choice after its script: a heal (phase 3), whom to attack
        // (phase 3), a buff (phase 3), a hostile talent (phase 2) through the
        // talent path (items spent from the same stacks; a refused cast falls
        // through), and the attack mode (phase 1).
        let (target, mode) = if crate::ai::tactics::decides_for(self, actor, target) {
            match self.smart_attack(owner, actor, target, mode) {
                Some(attack) => attack,
                None => return ScriptAttack::Talent,
            }
        } else if crate::ai::enemy::enemy_decides_for(self, actor, target) {
            // (ADR-0056 decision 13) Smart enemy tactics: phases 1 and 2 for a
            // creature hostile to the party.
            match self.smart_enemy_attack(owner, actor, target, mode) {
                Some(attack) => attack,
                None => return ScriptAttack::Talent,
            }
        } else {
            (target, mode)
        };
        let id = self.next_action_id();
        self.push_attack(
            actor,
            id,
            AttackAction::new(target, AttackSource::Script { passive }).with_mode(mode),
        );
        Attack(mode)
    }

    /// Reports the attacks on `actor`'s queue that `remove` selects as
    /// ended with `reason` (called before they are removed).
    pub(crate) fn report_attacks(
        &mut self,
        actor: EntityId,
        reason: AttackEndReason,
        remove: impl Fn(&QueuedAction) -> bool,
    ) {
        let ended: Vec<(ActionId, EntityId, u32)> = self
            .script
            .as_deref()
            .and_then(|s| s.objects.get(&actor))
            .map(|o| {
                o.actions
                    .iter()
                    .filter(|q| remove(q))
                    .filter_map(|q| match &q.action {
                        Action::Attack(a) => Some((q.id, a.target, a.rounds)),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        // (ADR-0022 amendment 33) The round clock is the creature's, not the
        // action's: a round cut here still paces the actor's next one.
        let cut = self
            .script
            .as_deref()
            .and_then(|s| s.objects.get(&actor)?.actions.front())
            .filter(|q| remove(q))
            .and_then(|q| match &q.action {
                Action::Attack(a) => a.round.as_ref().map(|r| r.end_tick),
                // (Amendment 35) A cast or an item use that has begun paces
                // it too; an instant or fake one begins no round.
                Action::Cast(a) if !a.flags.instant && !a.flags.fake => {
                    a.round.as_ref().map(|r| r.end_tick)
                }
                _ => None,
            });
        if let Some(end) = cut
            && reason != AttackEndReason::ActorDead
        {
            // An item used inside a running round ends
            // before it: the later of the two deadlines stands.
            let at = self.combat.next_round_at.entry(actor).or_insert(0);
            *at = (*at).max(end.saturating_add(1));
            self.combat.stats.rounds_cut += 1;
        }
        for (action, target, rounds) in ended {
            self.report_attack_end(action, actor, target, rounds, reason);
        }
        // The casts the same clearing ends (ADR-0028).
        self.report_cast_ends(actor, crate::powers::failure_for(reason), &remove);
    }

    fn report_attack_end(
        &mut self,
        action: ActionId,
        actor: EntityId,
        target: EntityId,
        rounds: u32,
        reason: AttackEndReason,
    ) {
        let tick = self.tick();
        bump(&mut self.combat.stats.ends, &end_name(reason));
        self.out.push(CoreEvent::AttackEnded {
            tick,
            action,
            actor,
            target,
            rounds,
            reason,
        });
    }

    /// Defers an end to the committed round at the front of `actor`'s
    /// queue; returns the tick it will end (a player's attack releases at
    /// the end of its clip, ADR-0047), or `None` when the front action is
    /// not a committed round.
    fn defer_front(&mut self, actor: EntityId, deferred: Deferred) -> Option<u64> {
        let now = self.now();
        let q = self
            .script
            .as_deref_mut()?
            .objects
            .get_mut(&actor)?
            .actions
            .front_mut()?;
        if !q.started {
            return None;
        }
        match &mut q.action {
            Action::Attack(a) => {
                let round = a.round.as_ref()?;
                let end = if matches!(a.source, AttackSource::Player(_)) {
                    release_tick(round).max(now)
                } else {
                    round.end_tick
                };
                a.deferred = Some(deferred);
                Some(end)
            }
            // A started cast is committed too (ADR-0028).
            Action::Cast(c) => {
                let end = c.round?.end_tick;
                c.deferred = Some(deferred);
                Some(end)
            }
            _ => None,
        }
    }

    /// What the player's `Replace` command (or a steer, with `steer`) does
    /// to `actor`'s queue: every action that is not a committed started
    /// one is reported (interactions `Cancelled(cause)`, attacks
    /// `Cancelled(cause)`) and removed; a committed round at the front is
    /// kept and its end deferred. Without one, the actor's locomotion
    /// stops (`stop`). Returns the deferred round's last tick, if one was
    /// kept. The cancel rule is `crate::script::steer_cancels`, the one
    /// place ADR-0015 decision 3 is expressed.
    pub(crate) fn clear_for_player(
        &mut self,
        actor: EntityId,
        cause: CancelCause,
        stop: SteerStopReason,
    ) -> Option<u64> {
        self.clear_for_player_with(actor, cause, stop, Deferred::Replaced)
    }

    pub(crate) fn clear_for_player_with(
        &mut self,
        actor: EntityId,
        cause: CancelCause,
        stop: SteerStopReason,
        deferred: Deferred,
    ) -> Option<u64> {
        self.cancel_interactions(actor, cause);
        self.report_attacks(
            actor,
            AttackEndReason::Cancelled(cause),
            crate::script::steer_cancels,
        );
        if let Some(state) = self.script.as_deref_mut()
            && let Some(o) = state.objects.get_mut(&actor)
        {
            let before = o.actions.len();
            o.actions.retain(|q| !crate::script::steer_cancels(q));
            if cause == CancelCause::Steer {
                state.stats.actions_cancelled_by_steer += (before - o.actions.len()) as u64;
            }
        }
        let kept = self.defer_front(actor, deferred);
        match kept {
            None => self.replace_locomotion(actor, Locomotion::Idle, Some(stop)),
            Some(_) if deferred == Deferred::Replaced => {
                self.combat.stats.replaces_deferred += 1;
            }
            Some(_) => {}
        }
        kept
    }

    /// An accepted non-`Stop` steer during a committed round: the steer
    /// waits for the round's end (`SteerSuppressed`).
    /// `false` when no committed round is at the front (the caller applies
    /// the steer at once).
    pub(crate) fn suppress_steer(&mut self, actor: EntityId, heading: Facing, gait: Gait) -> bool {
        let committed = self
            .script
            .as_deref()
            .and_then(|s| s.objects.get(&actor))
            .and_then(|o| o.actions.front())
            .is_some_and(|q| q.started && q.action.is_committed());
        if !committed {
            return false;
        }
        if self.front_cast(actor).is_some() {
            self.power_stats_mut().steers_suppressed += 1;
        }
        let Some(until) = self.clear_for_player_with(
            actor,
            CancelCause::Steer,
            SteerStopReason::Attack,
            Deferred::Steer { heading, gait },
        ) else {
            return false;
        };
        self.combat.stats.steers_suppressed += 1;
        let tick = self.tick();
        self.out.push(CoreEvent::SteerSuppressed {
            tick,
            actor,
            until: Tick(until),
        });
        true
    }

    /// A `Stop` steer: drops a steer that waits for a round (the attack
    /// goes on). `true` when there was one.
    pub(crate) fn drop_deferred_steer(&mut self, actor: EntityId) -> bool {
        let Some(q) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.objects.get_mut(&actor))
            .and_then(|o| o.actions.front_mut())
        else {
            return false;
        };
        let deferred = match &mut q.action {
            Action::Attack(a) => &mut a.deferred,
            Action::Cast(c) => &mut c.deferred,
            _ => return false,
        };
        if matches!(deferred, Some(Deferred::Steer { .. })) {
            *deferred = None;
            return true;
        }
        false
    }

    fn store_attack(&mut self, actor: EntityId, id: ActionId, a: AttackAction) {
        if let Some(q) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.objects.get_mut(&actor))
            .and_then(|o| o.actions.front_mut())
            && q.id == id
        {
            q.action = Action::Attack(a);
        }
    }

    fn pop_attack(&mut self, actor: EntityId, id: ActionId) {
        if let Some(o) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.objects.get_mut(&actor))
            && o.actions.front().is_some_and(|q| q.id == id)
        {
            o.actions.pop_front();
        }
    }

    fn end_attack(
        &mut self,
        actor: EntityId,
        id: ActionId,
        a: &AttackAction,
        reason: AttackEndReason,
    ) {
        if let Some(e) = self.entities.get_mut(&actor)
            && e.locomotion.cause() == Some(MoveCause::Action(id))
        {
            e.locomotion = Locomotion::Idle;
        }
        self.pop_attack(actor, id);
        self.report_attack_end(id, actor, a.target, a.rounds, reason);
        if let Some(Deferred::Steer { heading, gait }) = a.deferred {
            self.apply_deferred_steer(actor, heading, gait);
        } else if reason == AttackEndReason::TargetDead
            && let AttackSource::Player(command) = a.source
        {
            self.leader_next_foe(actor, command);
        }
    }

    /// (ADR-0056 decision 16, amendment 2) The character the player controls
    /// does not stand idle in the middle of a fight: when its own attack ends
    /// because the target died, with nothing else queued or ordered and play
    /// in the world, it attacks the nearest foe it sees that is in the current
    /// fight ([`crate::ai::support::engaged_foe_in_view`], the companions'
    /// rule). With none, it stops as before. The new attack is the player's
    /// own (same command), so a steer or any new command ends it.
    fn leader_next_foe(&mut self, actor: EntityId, command: CommandId) {
        if self.control.leader() != Some(actor)
            || self.is_dead(actor)
            || !matches!(self.control.context(), PlayContext::World)
            || self.order_count(actor) > 0
        {
            return;
        }
        let idle = self
            .script
            .as_deref()
            .and_then(|s| s.objects.get(&actor))
            .is_some_and(|o| o.actions.is_empty());
        if !idle {
            return;
        }
        let Some(next) = crate::ai::support::engaged_foe_in_view(self, actor) else {
            return;
        };
        let id = self.next_action_id();
        self.push_attack(
            actor,
            id,
            AttackAction::new(next, AttackSource::Player(command)),
        );
        self.combat.stats.leader_next_foe += 1;
    }

    /// Party combat propagation, run for each side of a
    /// round (hit or miss): every other living party member within
    /// [`PARTY_JOIN_RANGE_MM`] of `side` (when it is in combat already;
    /// otherwise within its sight range) that is hostile to `opposing` is put
    /// in combat until `until`, as the two fighters are. Nothing else: no
    /// target, no action, no script. Its in-combat ranges (row 18) and the
    /// rest of what reads the combat flag follow from that.
    fn party_join_combat(&mut self, side: EntityId, opposing: EntityId, until: u64) {
        let members: Vec<EntityId> = self.control.party().to_vec();
        for m in members {
            if m == side || m == opposing || self.is_dead(m) {
                continue;
            }
            if hostility(self, m, opposing) != Hostility::Hostile {
                continue;
            }
            let reach = if self.in_combat(m) {
                PARTY_JOIN_RANGE_MM
            } else {
                match self.perceiver(m) {
                    Some(p) => self.perception_ranges(m, p).0,
                    None => continue,
                }
            };
            let limit = i128::from(reach) * i128::from(reach);
            if !crate::ai::tactics::distance_sq(self, side, m).is_some_and(|d| d <= limit) {
                continue;
            }
            let c = self.combatant_mut(m);
            if c.combat_until.is_none_or(|u| u < until) {
                c.combat_until = Some(until);
                c.fake_until = None;
                self.combat.stats.party_combat_joined += 1;
            }
        }
    }

    /// The steer a committed round deferred, at the round's end: the rest
    /// of the queue is cancelled by the steer rule and the steer starts.
    pub(crate) fn apply_deferred_steer(&mut self, actor: EntityId, heading: Facing, gait: Gait) {
        // Orders given after the steer was accepted go with the queue.
        self.drop_orders(actor, cotoroid_protocol::OrderDropReason::Steer);
        self.cancel_interactions(actor, CancelCause::Steer);
        self.report_attacks(
            actor,
            AttackEndReason::Cancelled(CancelCause::Steer),
            crate::script::steer_cancels,
        );
        if let Some(state) = self.script.as_mut()
            && let Some(obj) = state.objects.get_mut(&actor)
        {
            let before = obj.actions.len();
            obj.actions.retain(|q| !crate::script::steer_cancels(q));
            state.stats.actions_cancelled_by_steer += (before - obj.actions.len()) as u64;
        }
        self.replace_locomotion(actor, Locomotion::Steer { heading, gait }, None);
    }

    pub(crate) fn queue_hook(&mut self, owner: EntityId, hook: ScriptHook) {
        self.queue_assault_hook(owner, hook, None);
    }

    /// [`queue_hook`](Self::queue_hook), due at tick `due` (now when that has
    /// passed).
    pub(crate) fn queue_hook_at(&mut self, due: u64, owner: EntityId, hook: ScriptHook) {
        self.queue_source_hook(due, owner, hook, None);
    }

    /// [`queue_hook`](Self::queue_hook) for an attack on, or damage to,
    /// `owner` by `source`: the run reads that source as its attacker
    /// (ADR-0022 amendment 34).
    pub(crate) fn queue_assault_hook(
        &mut self,
        owner: EntityId,
        hook: ScriptHook,
        source: Option<EntityId>,
    ) {
        self.queue_source_hook(0, owner, hook, source);
    }

    fn queue_source_hook(
        &mut self,
        due: u64,
        owner: EntityId,
        hook: ScriptHook,
        source: Option<EntityId>,
    ) {
        let present = self
            .script
            .as_deref()
            .and_then(|s| s.objects.get(&owner))
            .is_some_and(|o| o.hooks.contains_key(&hook));
        if !present {
            return;
        }
        bump(&mut self.combat.stats.hooks, hook_name(hook));
        let due = due.max(self.now());
        self.queue_job(
            due,
            Job::Hook {
                owner: ScriptObject::Entity(owner),
                hook,
                data: EventData {
                    assault: source.map(|source| crate::script::Assault {
                        victim: owner,
                        source,
                    }),
                    ..EventData::default()
                },
            },
        );
    }

    /// Phase 2: one step of the attack at the front of `owner`'s queue
    /// (see the module docs).
    pub(crate) fn step_attack(&mut self, owner: ScriptObject, id: ActionId, mut a: AttackAction) {
        let ScriptObject::Entity(actor) = owner else {
            if let Some(o) = self.script.as_deref_mut().and_then(|s| s.obj_mut(owner)) {
                o.actions.pop_front();
            }
            return;
        };
        let now = self.now();
        if let Some(mut round) = a.round.clone() {
            // Every attack of the round whose time has come lands, in
            // resolution order (66a).
            let knocks = self.power_mode_knocks(actor);
            let mut due = Vec::new();
            if now >= round.hit_tick
                && let Some(hit) = round.pending.take()
            {
                due.push((
                    hit.0,
                    hit.1,
                    false,
                    rounds::strike_mode(&round, knocks),
                    true,
                ));
            }
            for extra in &mut round.extra {
                if now >= extra.hit_tick
                    && let Some(hit) = extra.pending.take()
                {
                    due.push((hit.0, hit.1, extra.off_hand, None, false));
                }
            }
            if !due.is_empty() {
                a.round = Some(round.clone());
                for (amount, damage_type, off_hand, stun, first) in due {
                    if !self.land_hit(actor, id, a.target, amount, damage_type, off_hand) {
                        continue;
                    }
                    if let Some(mode) = stun {
                        self.apply_mode_strike(actor, a.target, mode);
                    }
                    if first {
                        self.apply_echani_strike(actor, a.target);
                    }
                }
            }
            let released = now < round.end_tick && self.swing_released(&a, &round, now);
            if released {
                self.combat
                    .next_round_at
                    .insert(actor, round.end_tick.saturating_add(1));
                self.combat.stats.swing_releases += 1;
            }
            if released || now >= round.end_tick {
                self.end_round(actor, id, &mut a, round.index);
                match self.after_round(actor, &a) {
                    // (ADR-0047 amendment 2) With nothing to hand back to, the
                    // feat's attack carries on as the default attack.
                    Some(AttackEndReason::OrderDone) if self.order_carries_on(actor) => {
                        a.order = false;
                    }
                    Some(reason) => {
                        self.end_attack(actor, id, &a, reason);
                        return;
                    }
                    None => {}
                }
            }
            self.store_attack(actor, id, a);
            return;
        }
        if let Some(reason) = self.before_round(actor, &a) {
            self.end_attack(actor, id, &a, reason);
            return;
        }
        // A party member's attack waits out a
        // conversation; it neither starts a round nor walks to its target.
        if self.party_shielded(actor) {
            bump(&mut self.combat.stats.conversation_party, "attack_held");
            self.store_attack(actor, id, a);
            return;
        }
        let (Some(here), Some(there)) = (
            self.entities.get(&actor).map(|e| e.position),
            self.entities.get(&a.target).map(|e| e.position),
        ) else {
            return;
        };
        let weapon = self.weapon_profile(actor);
        let range = self.attack_range_mm(actor, a.target, &weapon);
        // (ADR-0022 amendment 8) A ranged round also needs a clear line: a
        // shooter in range behind a wall or a closed door walks round to
        // get one, or ends `Unreachable` as a melee fighter does.
        let in_range = if weapon.ranged {
            within(here, there, range)
        } else {
            self.in_reach_of(actor, a.target, range)
        };
        let clear = !weapon.ranged || self.line_of_sight(actor, a.target).unwrap_or(true);
        if in_range && !clear {
            self.combat.stats.sight_blocked_ticks += 1;
        }
        if in_range && clear {
            a.plans = 0;
            a.held_until = None;
            // (ADR-0047) A released round's old end still paces the next.
            if let Some(&at) = self.combat.next_round_at.get(&actor) {
                if now < at {
                    self.combat.stats.round_gate_waits += 1;
                    self.stop_and_face(actor, id, a.target);
                    self.store_attack(actor, id, a);
                    return;
                }
                self.combat.next_round_at.remove(&actor);
            }
            // (66a) Initiative: two fighters starting against each other in
            // the same tick; the loser waits one tick.
            if self.initiative_hold(actor, a.target, now) {
                self.combat.stats.initiative_holds += 1;
                self.hold_for_round(actor, id, a.target);
                self.store_attack(actor, id, a);
                return;
            }
            if self.duel_phase_wait(actor, a.target, now) {
                self.hold_for_round(actor, id, a.target);
                self.store_attack(actor, id, a);
                return;
            }
            self.start_round(actor, id, &mut a, &weapon);
            self.store_attack(actor, id, a);
            return;
        }
        if let Some(until) = a.held_until {
            if now < until {
                self.stop_and_face(actor, id, a.target);
                self.store_attack(actor, id, a);
                return;
            }
            a.held_until = None;
            a.approach = None;
            a.plans = 0;
            if let Some(e) = self.entities.get_mut(&actor) {
                e.gave_up = None;
                e.progress = crate::blocking::Progress::default();
            }
        }
        let goal = ApproachGoal {
            target: Some(a.target),
            there,
            range,
            stop: SteerStopReason::Attack,
            chase: true,
            reach_across: false,
        };
        match self.approach_step(actor, id, goal, &mut a.approach, &mut a.plans) {
            ApproachStep::Walking | ApproachStep::Planned => self.store_attack(actor, id, a),
            ApproachStep::Unreachable if self.waits_its_turn(actor, id, &a) => {
                a.held_until = Some(now.saturating_add(HELD_RETRY_TICKS));
                self.combat.stats.held_retries += 1;
                self.store_attack(actor, id, a);
            }
            ApproachStep::Unreachable => {
                self.end_attack(actor, id, &a, AttackEndReason::Unreachable);
            }
        }
    }

    /// (ADR-0047 section 3) Whether a player's round ends now, before its
    /// last tick: it has a deferred end or a dead target, and its release
    /// tick has come.
    fn swing_released(&self, a: &AttackAction, round: &RoundState, now: u64) -> bool {
        if !matches!(a.source, AttackSource::Player(_)) {
            return false;
        }
        let target_dead = !self.entities.contains_key(&a.target)
            || self.is_dead(a.target)
            || self.object_destroyed(a.target);
        if target_dead {
            return now >= round.last_hit_tick();
        }
        a.deferred.is_some() && now >= release_tick(round)
    }

    /// Why an attack without a round in progress ends now, if it does.
    fn before_round(&self, actor: EntityId, a: &AttackAction) -> Option<AttackEndReason> {
        if !self.entities.contains_key(&a.target) {
            return Some(AttackEndReason::TargetGone);
        }
        if self.is_dead(a.target) || self.object_destroyed(a.target) {
            return Some(AttackEndReason::TargetDead);
        }
        // A bash ends when its object is no longer locked (ADR-0030).
        if matches!(a.source, AttackSource::Bash(_)) && !self.is_locked(a.target) {
            return Some(AttackEndReason::NoLongerBashable);
        }
        if self.is_dead(actor) {
            return Some(AttackEndReason::ActorDead);
        }
        match a.deferred {
            Some(Deferred::Steer { .. }) => {
                return Some(AttackEndReason::Cancelled(CancelCause::Steer));
            }
            Some(Deferred::Replaced) => {
                return Some(AttackEndReason::Cancelled(CancelCause::Replaced));
            }
            None => {}
        }
        if matches!(a.source, AttackSource::Player(_)) {
            if matches!(self.control.context(), PlayContext::Conversation { .. }) {
                return Some(AttackEndReason::Cancelled(CancelCause::Conversation));
            }
            if hostility(self, actor, a.target) != Hostility::Hostile {
                return Some(AttackEndReason::NotHostile);
            }
        }
        None
    }

    /// Why an attack ends when a round ends, if it does.
    fn after_round(&self, actor: EntityId, a: &AttackAction) -> Option<AttackEndReason> {
        if let Some(reason) = self.before_round(actor, a) {
            return Some(reason);
        }
        // ADR-0047: an order is one round; the attack behind it resumes.
        if a.order && !a.until_dead {
            return Some(AttackEndReason::OrderDone);
        }
        // ADR-0022 amendment 6: a script's attack yields at the
        // end of a round to a `DoCommand` queued right behind it. The
        // reference engines end the action after one round (table of
        // section 1), and a cutscene that assigns its finishing blow to a
        // fighter with `AssignCommand(ActionDoCommand(...))` depends on it.
        if matches!(a.source, AttackSource::Script { .. })
            && self.command_waits_behind_attack(actor)
        {
            return Some(AttackEndReason::Cancelled(CancelCause::Replaced));
        }
        // ADR-0022 amendment 20: "until the target is
        // dead" has no end against a target that cannot die, so there a
        // script's attack takes the reference engines' one round. A
        // cutscene's single shot at a duellist its own scripts hold at
        // 1 hit point (or make plot) stops; an AI that wants to go on
        // re-queues its attack from `OnEndCombatRound`, as it does every
        // round anyway.
        if matches!(a.source, AttackSource::Script { .. }) && self.held_at_floor(a.target) {
            return Some(AttackEndReason::Cancelled(CancelCause::Replaced));
        }
        None
    }

    /// Whether `target` cannot lose another hit point to a blow: its plot
    /// flag, or its minimum-one-hit-point flag at 1 hit point.
    fn held_at_floor(&self, target: EntityId) -> bool {
        self.sheet(target)
            .is_some_and(|s| s.plot || (s.min_one_hp && s.hit_points <= 1))
    }

    /// A `DoCommand` is the action right behind the attack at the front of
    /// `actor`'s queue.
    fn command_waits_behind_attack(&self, actor: EntityId) -> bool {
        self.script
            .as_deref()
            .and_then(|s| s.objects.get(&actor))
            .and_then(|o| o.actions.get(1))
            .is_some_and(|q| matches!(q.action, Action::DoCommand(_)))
    }

    /// The attack bonus of `attacker` with `weapon` and the damage
    /// modifiers of a hit, from the derived view (ADR-0026 decision 3): the
    /// base attack bonus of its class list plus the effective Strength
    /// modifier (melee) or Dexterity modifier (ranged), reone
    /// `Creature::getAttackBonus`, plus the attack bonuses of its effects;
    /// damage adds the effective Strength modifier in melee (xoreos
    /// `computeWeaponDamage`) and the damage bonuses of its effects. A
    /// source that adds nothing is left out.
    fn attack_modifiers(
        &self,
        attacker: EntityId,
        weapon: &WeaponProfile,
    ) -> (Vec<Modifier>, Vec<Modifier>, u64) {
        self.attack_modifiers_of(attacker, weapon, self.derived(attacker))
    }

    /// [`Self::attack_modifiers`] from a derived view that is given (the item
    /// screens read one with another weapon's effects).
    pub(crate) fn attack_modifiers_of(
        &self,
        attacker: EntityId,
        weapon: &WeaponProfile,
        derived: Option<crate::derived::Derived>,
    ) -> (Vec<Modifier>, Vec<Modifier>, u64) {
        let incomplete = u64::from(derived.as_ref().is_some_and(|d| d.values.incomplete));
        let v = derived.map(|d| d.values).unwrap_or_default();
        let ability = if weapon.ranged {
            Modifier {
                source: ModifierSource::Dexterity,
                value: v.attack_dexterity,
            }
        } else {
            Modifier {
                source: ModifierSource::Strength,
                value: v.modifiers.str,
            }
        };
        let mut bonus = vec![
            Modifier {
                source: ModifierSource::BaseAttackBonus,
                value: v.base_attack_bonus,
            },
            ability,
        ];
        if v.attack_effects != 0 {
            bonus.push(Modifier {
                source: ModifierSource::Effect,
                value: v.attack_effects,
            });
        }
        // weapon focus (attack) and specialisation (damage).
        let (focus, specialisation) = match weapon.source {
            cotoroid_protocol::WeaponSource::Item { base_item } => {
                self.weapon_feat_bonuses(attacker, i32::try_from(base_item).unwrap_or(-1))
            }
            _ => (0, 0),
        };
        if focus != 0 {
            bonus.push(Modifier {
                source: ModifierSource::Feat,
                value: focus,
            });
        }
        self.push_standing_bonuses(attacker, weapon.ranged, &mut bonus);
        let mut damage = if weapon.ranged {
            Vec::new()
        } else {
            vec![Modifier {
                source: ModifierSource::Strength,
                value: v.modifiers.str,
            }]
        };
        if v.damage_effects != 0 {
            damage.push(Modifier {
                source: ModifierSource::Effect,
                value: v.damage_effects,
            });
        }
        let feats = specialisation + self.prestige_damage(attacker, weapon.ranged);
        if feats != 0 {
            damage.push(Modifier {
                source: ModifierSource::Feat,
                value: feats,
            });
        }
        (bonus, damage, incomplete)
    }

    /// The defence of `target`, from the derived view (ADR-0026 decision
    /// 3): 10, its Dexterity modifier (capped by its armour, none while
    /// helpless), the class defence bonus of each class at its level
    /// (`acbonus.2da`; KotOR.js `getAC`; reone omits the class term), and,
    /// when they add something, its armour, its natural armour and its
    /// effects. A door or placeable has no defence at all: 0.
    fn defence_modifiers(&self, target: EntityId) -> (Vec<Modifier>, u64) {
        if self
            .entities
            .get(&target)
            .is_some_and(|e| matches!(e.kind, EntityKind::Door | EntityKind::Placeable))
        {
            let nothing = Modifier {
                source: ModifierSource::DefenceBase,
                value: 0,
            };
            return (vec![nothing], 0);
        }
        let derived = self.derived(target);
        let incomplete = u64::from(derived.as_ref().is_some_and(|d| d.values.incomplete));
        let d = derived
            .map(|d| d.values.defence)
            .unwrap_or(cotoroid_rules::DefenceParts {
                base: cotoroid_rules::BASE_DEFENCE,
                ..cotoroid_rules::DefenceParts::default()
            });
        let mut out = vec![
            Modifier {
                source: ModifierSource::DefenceBase,
                value: d.base,
            },
            Modifier {
                source: ModifierSource::Dexterity,
                value: d.dexterity,
            },
            Modifier {
                source: ModifierSource::ClassDefence,
                value: d.class,
            },
        ];
        for (source, value) in [
            (ModifierSource::Armour, d.armour),
            (ModifierSource::NaturalArmour, d.natural),
            (ModifierSource::Effect, d.effects),
        ] {
            if value != 0 {
                out.push(Modifier { source, value });
            }
        }
        // (66a) A mode the target fights with lowers its own defence until
        // its round ends (Flurry, Critical Strike, Sniper Shot).
        if let Some(m) = self.mode_defence(target) {
            out.push(m);
        }
        (out, incomplete)
    }

    /// Everything one round of `actor`'s attack with `weapon` and `mode` on
    /// `target` is rolled from: its attacks in resolution order, the defence
    /// and the effects. Pure (a read of the world); [`Self::start_round`] rolls
    /// exactly this and `Query::AttackPreview` reads the odds of exactly this,
    /// so the two cannot drift (ADR-0047 section 5).
    pub(crate) fn attack_inputs(
        &self,
        actor: EntityId,
        target: EntityId,
        weapon: &WeaponProfile,
        mode: Option<ModeUse>,
    ) -> AttackInputs {
        let (bonus, damage_mods, a_incomplete) = self.attack_modifiers(actor, weapon);
        let (defence, d_incomplete) = self.defence_modifiers(target);
        let mut specs = self.plan_attacks(actor, weapon, mode, &bonus, &damage_mods);
        // (81) What the weapon of each attack adds against this target: the
        // racial and alignment bonuses, the dice, massive criticals.
        for spec in &mut specs {
            if let Some(item) = self.hand_item(actor, spec.off_hand) {
                let props = self.weapon_hit_props(item, target);
                props.add_to(&mut spec.bonus, &mut spec.damage);
                spec.extra.extend(props.dice);
                spec.bonus_damage = props.bonus;
                // No damage: the base dice subtotal is zero;
                // the modifiers and bonuses after it still apply.
                if self.has_no_damage(item) {
                    spec.weapon.dice = 0;
                }
                spec.extra.extend(self.mastery_dice(actor));
            }
        }
        self.push_target_bonuses(actor, target, &mut specs);
        // assured hits, deflection, concealment and miss chance.
        let mut fx = self.attack_effects(actor, target, weapon.ranged);
        let mut defence = defence;
        // The forms of both sides, last.
        self.apply_form_combat(actor, target, &mut specs, &mut defence, &mut fx);
        AttackInputs {
            specs,
            defence,
            fx,
            incomplete: a_incomplete + d_incomplete,
        }
    }

    /// The clip families an attack of `attacker` tries, in preference
    /// order, as stems without the variant number (`m2a` for `m2a1..m2a5`;
    /// ADR-0022 amendment 2).
    fn attack_stems(&self, attacker: EntityId, weapon: &WeaponProfile) -> Vec<String> {
        let wield = self.combat_wield(attacker);
        let stems: Vec<String> = match wield {
            0 => {
                if weapon.ranged {
                    vec!["b0a".into(), "g0a".into(), "m0a".into(), "g8a".into()]
                } else {
                    vec!["m0a".into(), "g0a".into(), "g8a".into()]
                }
            }
            5 | 6 | 7 | 9 => vec![
                format!("b{wield}a"),
                format!("g{wield}a"),
                "b5a".into(),
                "g8a".into(),
                "g0a".into(),
            ],
            1..=4 => vec![
                format!("m{wield}a"),
                format!("g{wield}a"),
                "g8a".into(),
                "g0a".into(),
            ],
            _ => vec!["g8a".into(), "m8a".into(), "g0a".into()],
        };
        stems
    }

    /// The variant to play among `available` (variant numbers, ascending):
    /// random among them without the one `attacker` played last, unless it
    /// is the only one. A family of two clips
    /// (`family` is how many clips the model has of it) may repeat its last
    /// swing: the original's two-clip baton family chooses with no prior
    /// exclusion (three or more keep it). The
    /// draw is on the variant stream, never on the dice (ADR-0022
    /// amendment 4); one choice draws nothing.
    fn pick_attack_variant(&mut self, attacker: EntityId, available: &[u8], family: usize) -> u8 {
        let last = self
            .combat
            .combatants
            .get(&attacker)
            .and_then(|c| c.last_attack_variant)
            .filter(|_| family != 2);
        let mut pool: Vec<u8> = available
            .iter()
            .copied()
            .filter(|k| Some(*k) != last)
            .collect();
        if pool.is_empty() {
            pool = available.to_vec();
        }
        let Some(first) = pool.first().copied() else {
            return 1;
        };
        let k = pool
            .get(self.combat.variants.pick(pool.len()))
            .copied()
            .unwrap_or(first);
        self.combatant_mut(attacker).last_attack_variant = Some(k);
        k
    }

    /// The attack animation of `attacker`'s model: its name, its length in
    /// ticks (when the model has it) and the damage offset in the round.
    /// The family is the first of [`Self::attack_stems`] whose `a1` the
    /// model has; the variant is one of that family's `a1..a5` the model has,
    /// never the one played last (B1 of the combat-feel review). A blaster
    /// family (`b<w>a`) always plays `a1`: its other clips are the Rapid
    /// Shot, Sniper Shot and Power Blast modes ([`RANGED_ORDINARY_VARIANT`]).
    fn attack_timing(
        &mut self,
        attacker: EntityId,
        weapon: &WeaponProfile,
    ) -> (String, Option<u64>, Option<u64>) {
        let stems = self.attack_stems(attacker, weapon);
        let model = self
            .script
            .as_deref()
            .and_then(|s| s.animations.get(&attacker))
            .cloned();
        let found = model.as_ref().and_then(|m| {
            stems.iter().find_map(|stem| {
                let mut available: Vec<u8> = (1..=ATTACK_VARIANTS)
                    .filter(|k| m.length(&format!("{stem}{k}")).is_some())
                    .collect();
                if stem.starts_with('b') {
                    available.retain(|k| *k == RANGED_ORDINARY_VARIANT);
                }
                available.contains(&1).then(|| (stem.clone(), available))
            })
        });
        match (model, found) {
            (Some(m), Some((stem, available))) => {
                let k = self.pick_attack_variant(attacker, &available, available.len());
                let name = format!("{stem}{k}");
                let ticks = m
                    .length(&name)
                    .map(|l| crate::script::animation::scaled_ticks(l, 1000));
                let hit = m
                    .event_time(&name, HIT_EVENT)
                    .map(|t| crate::script::animation::scaled_ticks(t, 1000));
                (name, ticks, hit)
            }
            _ => (
                format!("{}1", stems.first().map_or("g8a", String::as_str)),
                None,
                None,
            ),
        }
    }

    fn face(&mut self, actor: EntityId, target: EntityId) {
        let here = self.entities.get(&actor).map(|e| e.position);
        let there = self.entities.get(&target).map(|e| e.position);
        if let (Some(h), Some(t)) = (here, there)
            && let Some(f) = facing_from_direction(t.x_mm - h.x_mm, t.y_mm - h.y_mm)
            && let Some(e) = self.entities.get_mut(&actor)
        {
            e.facing = f;
        }
    }

    /// Whether `entity` is a party member while a conversation is open: its
    /// attacks wait, it takes no damage and shows no hit reaction
    /// (ADR-0012 amendment 23). A bark is not a
    /// conversation.
    pub(crate) fn party_shielded(&self, entity: EntityId) -> bool {
        matches!(self.control.context(), PlayContext::Conversation { .. })
            && self.control.in_party(entity)
    }

    fn is_staged(&self, entity: EntityId) -> bool {
        self.dialogue()
            .and_then(|d| d.active.as_ref())
            .and_then(|c| c.staging.as_ref())
            .is_some_and(|st| st.is_staged(entity))
    }

    fn check_actor_busy(&self, entity: EntityId) -> Option<ReactionSkippedReason> {
        if let Some(e) = self.entities.get(&entity)
            && e.locomotion != Locomotion::Idle
        {
            return Some(ReactionSkippedReason::BusyMoving);
        }
        if let Some(state) = self.script.as_ref()
            && let Some(obj) = state.objects.get(&entity)
            && let Some(front) = obj.actions.front()
        {
            match &front.action {
                Action::Animate { .. } => {
                    return Some(ReactionSkippedReason::BusyAnimating);
                }
                Action::Cast(_) => {
                    return Some(ReactionSkippedReason::BusyCasting);
                }
                Action::Attack(a)
                    if !a.round.as_ref().is_some_and(|round| {
                        round.visual_end_tick.is_some_and(|end| self.now() >= end)
                            && self.now() > round.last_hit_tick()
                            && self.now() < round.end_tick
                    }) =>
                {
                    return Some(ReactionSkippedReason::BusyAttacking);
                }
                _ => {}
            }
        }
        None
    }

    /// The round `actor` is fighting against `target`, if its front action
    /// is an attack on `target` with a round in progress.
    fn reciprocal_round(&self, actor: EntityId, target: EntityId) -> Option<RoundState> {
        let obj = self.script.as_ref()?.objects.get(&actor)?;
        obj.actions.front().and_then(|q| match &q.action {
            Action::Attack(a) if a.target == target => a.round.clone(),
            _ => None,
        })
    }

    fn reciprocal_round_end(&self, actor: EntityId, target: EntityId) -> Option<u64> {
        self.reciprocal_round(actor, target)
            .map(|round| round.end_tick)
    }

    /// Whether `actor`, in reach of `target`, waits before its round so that
    /// the two melee fighters' rounds start [`DUEL_PHASE_TICKS`] apart
    /// (ADR-0036 amendment 3): `target` is in a round against `actor` that
    /// started fewer ticks ago, both wield melee weapons, neither is staged.
    fn duel_phase_wait(&self, actor: EntityId, target: EntityId, now: u64) -> bool {
        matches!(self.combat_wield(actor), 1..=4)
            && matches!(self.combat_wield(target), 1..=4)
            && !self.is_staged(actor)
            && !self.is_staged(target)
            && self
                .reciprocal_round(target, actor)
                .is_some_and(|round| now < round.start.saturating_add(DUEL_PHASE_TICKS))
    }

    /// One tick of waiting for the duel phase: `actor` stops walking and
    /// faces `target`, as at the start of a round.
    fn hold_for_round(&mut self, actor: EntityId, id: ActionId, target: EntityId) {
        self.stop_and_face(actor, id, target);
        self.combat.stats.duel_phase_waits += 1;
    }

    /// Whether the attack `id`, whose walk has ended short of its target, is
    /// kept for another approach: a script gave it to a creature outside the
    /// party, and it was creatures that held the walk (ADR-0015 amendment 33). The player and the companions choose anew.
    fn waits_its_turn(&self, actor: EntityId, id: ActionId, a: &AttackAction) -> bool {
        matches!(a.source, AttackSource::Script { .. })
            && !self.control.party().contains(&actor)
            && self.entities.get(&actor).is_some_and(|e| {
                e.gave_up == Some(MoveCause::Action(id)) && e.progress.bumped_out()
            })
    }

    fn stop_and_face(&mut self, actor: EntityId, id: ActionId, target: EntityId) {
        if let Some(e) = self.entities.get_mut(&actor)
            && e.locomotion.cause() == Some(MoveCause::Action(id))
        {
            e.locomotion = Locomotion::Idle;
        }
        self.face(actor, target);
    }

    /// (66a) Whether `actor`, ready to start its first round against
    /// `target`, waits one tick because `target` won initiative: both are
    /// out of combat, `target`'s front attack is on `actor` with no round
    /// yet, and `target` is within its own reach (with a clear line for a
    /// ranged weapon), so both would start in this tick. Each rolls d20 plus
    /// its Dexterity modifier ([`World::initiative_roll`]); the higher total
    /// goes first, then the higher modifier, then the lower handle. The
    /// lower handle of the pair, which steps first, emits the contest.
    fn initiative_hold(&mut self, actor: EntityId, target: EntityId, now: u64) -> bool {
        // The winner of a contest decided earlier in this tick (the lower
        // handle steps first) has just started its first round against
        // `actor`: the loser starts one tick later.
        let just_started = self.front_attack(target).is_some_and(|(_, t)| {
            t.target == actor
                && t.round
                    .as_ref()
                    .is_some_and(|r| r.index == 1 && r.start == now)
        });
        let first_round = self.front_attack(actor).is_some_and(|(_, a)| a.rounds == 0);
        if just_started && first_round && self.initiative_contested_now(actor, target) {
            return true;
        }
        if self.in_combat(actor) || self.in_combat(target) || self.is_dead(target) {
            return false;
        }
        let ready = self
            .front_attack(target)
            .is_some_and(|(_, t)| t.target == actor && t.round.is_none());
        if !ready {
            return false;
        }
        let (Some(here), Some(there)) = (
            self.entities.get(&target).map(|e| e.position),
            self.entities.get(&actor).map(|e| e.position),
        ) else {
            return false;
        };
        let weapon = self.weapon_profile(target);
        let range = self.attack_range_mm(target, actor, &weapon);
        let clear = !weapon.ranged || self.line_of_sight(target, actor).unwrap_or(true);
        if !(within(here, there, range) && clear) {
            return false;
        }
        let (roll_a, mod_a) = (
            self.initiative_roll(actor, target),
            self.initiative_modifier(actor),
        );
        let (roll_t, mod_t) = (
            self.initiative_roll(target, actor),
            self.initiative_modifier(target),
        );
        let key = |roll: u32, m: i32| (i64::from(roll) + i64::from(m), m);
        let actor_first = match key(roll_a, mod_a).cmp(&key(roll_t, mod_t)) {
            std::cmp::Ordering::Greater => true,
            std::cmp::Ordering::Less => false,
            std::cmp::Ordering::Equal => actor < target,
        };
        if actor < target {
            self.combat.stats.initiative_contests += 1;
            let tick = self.tick();
            self.out.push(CoreEvent::InitiativeRolled {
                tick,
                actor,
                roll: roll_a,
                modifier: mod_a,
                opponent: target,
                opponent_roll: roll_t,
                opponent_modifier: mod_t,
                first: if actor_first { actor } else { target },
            });
        }
        !actor_first
    }

    /// (66a) Whether `actor` and `target` contested initiative in this tick
    /// (an `InitiativeRolled` of the pair is among this tick's events).
    fn initiative_contested_now(&self, actor: EntityId, target: EntityId) -> bool {
        let tick = self.tick();
        self.out.iter().rev().any(|e| {
            matches!(e, CoreEvent::InitiativeRolled { tick: t, actor: x, opponent: y, .. }
                if *t == tick && ((*x == actor && *y == target) || (*x == target && *y == actor)))
        })
    }

    /// (66a) The clip of an attack mode on `attacker`'s model, if it has it:
    /// melee `f<w>a1` Critical Strike, `f<w>a2` Flurry, `f<w>a3` Power
    /// Attack; ranged `b<w>a2` Rapid Shot, `b<w>a3` Sniper Shot, `b<w>a4`
    /// Power Blast (KotOR.js `calculateAttackAnimation`, ADR-0022
    /// amendment 5 decision 3).
    fn mode_clip(&self, attacker: EntityId, mode: &ModeUse) -> Option<String> {
        let wield = self.combat_wield(attacker);
        let clip = match mode.mode {
            cotoroid_protocol::AttackMode::CriticalStrike => format!("f{wield}a1"),
            cotoroid_protocol::AttackMode::Flurry => format!("f{wield}a2"),
            cotoroid_protocol::AttackMode::PowerAttack => format!("f{wield}a3"),
            cotoroid_protocol::AttackMode::RapidShot => format!("b{wield}a2"),
            cotoroid_protocol::AttackMode::SniperShot => format!("b{wield}a3"),
            _ => format!("b{wield}a4"),
        };
        self.script
            .as_deref()
            .and_then(|s| s.animations.get(&attacker))
            .is_some_and(|m| m.contains(&clip))
            .then_some(clip)
    }

    fn start_round(
        &mut self,
        actor: EntityId,
        id: ActionId,
        a: &mut AttackAction,
        weapon: &WeaponProfile,
    ) {
        let tick = self.tick();
        let now = tick.0;
        // (KotOR II) A duel's conditions read what is held.
        self.forfeit_on_attack(actor);
        // (ADR-0051) This round's streams: its clip first, its rolls below.
        let round_scope = self.pair_scope(StreamDomain::AttackRounds, actor, a.target);
        let variant_scope = self.pair_scope(StreamDomain::Variant, actor, a.target);
        self.combat.variants.select(variant_scope);
        if let Some(e) = self.entities.get_mut(&actor)
            && e.locomotion.cause() == Some(MoveCause::Action(id))
        {
            e.locomotion = Locomotion::Idle;
        }
        self.face(actor, a.target);
        // (66a) The mode of this round: the action's, taken by its first
        // round, and dropped (counted) when the weapon no longer fits it.
        let mode = a.mode.take().filter(|m| {
            let fits = m.mode.ranged() == weapon.ranged;
            if !fits {
                self.combat.stats.modes_dropped += 1;
            }
            fits
        });
        let AttackInputs {
            mut specs,
            defence,
            fx,
            incomplete,
        } = self.attack_inputs(actor, a.target, weapon, mode);
        self.combat.stats.rules_unavailable += incomplete;
        let attacker_wield = self.combat_wield(actor);
        let attacker_model = self
            .script
            .as_deref()
            .and_then(|s| s.animations.get(&actor).cloned());
        let mode_clip = mode.as_ref().and_then(|m| self.mode_clip(actor, m));
        // (69j) A ranged round's clip does not wait on the rolls: it is
        // chosen first, and a discharge profile it fires carries no more
        // rolls than it has shots (ADR-0022 amendment 13).
        // The clip draws on the variant stream, the rolls on the dice, so
        // choosing it first changes neither.
        // The profile suffix the mode asks for; a
        // non-humanoid shooter's clips do not name it.
        let mode_variant = mode.as_ref().and_then(|m| match m.mode {
            cotoroid_protocol::AttackMode::RapidShot => Some(2),
            cotoroid_protocol::AttackMode::SniperShot => Some(3),
            cotoroid_protocol::AttackMode::PowerBlast => Some(4),
            _ => None,
        });
        let ranged_clip = weapon.ranged.then(|| {
            mode_clip
                .clone()
                .unwrap_or_else(|| self.attack_timing(actor, weapon).0)
        });
        let shots = ranged_clip
            .as_deref()
            .filter(|clip| {
                attacker_model
                    .as_ref()
                    .is_none_or(|m| m.event_times(clip, HIT_EVENT).is_empty())
            })
            .and_then(|clip| {
                ranged::profile_shots(
                    self.shooter(actor),
                    Some(clip),
                    attacker_wield,
                    mode_variant,
                )
            });
        // (66a) Every attack of the round, resolved now in a fixed order:
        // one resolution per attack (ADR-0022 amendment 12).
        let carried = rounds::capped_attacks(specs.len(), shots);
        self.combat.stats.uncarried_attacks +=
            u64::try_from(specs.len().saturating_sub(carried)).unwrap_or(0);
        specs.truncate(carried);
        let round = self.combat.dice.next_ordinal(round_scope);
        let results: Vec<(rounds::AttackSpec, resolve::Resolution)> = specs
            .into_iter()
            .enumerate()
            .map(|(place, spec)| {
                // Each attack of each round has its own stream: a miss, which
                // draws fewer dice than a hit, moves no later attack.
                self.combat.dice.open_stream(dice::stream_key(
                    StreamDomain::Event,
                    &[round_scope, round, place as u64],
                ));
                let r = resolve::resolve_full(
                    &mut self.combat.dice,
                    &spec.weapon,
                    &spec.bonus,
                    &defence,
                    &spec.damage,
                    &fx,
                    &spec.extra,
                    &spec.bonus_damage,
                );
                (spec, r)
            })
            .collect();
        let Some((_, first)) = results.first() else {
            return;
        };
        let first_hit = first.hit;
        let first_deflected = first.deflected;

        let defender_wield = self.combat_wield(a.target);
        // A blow is lethal only if it can kill: a plot or minimum-one-hit-point
        // creature survives every hit (ADR-0036 amendment 3). The round's
        // attacks count together.
        let target_sheet = self.entities.get(&a.target).and_then(|e| e.sheet.as_ref());
        let target_hp = target_sheet.map_or(0, |s| s.hit_points);
        let can_die = target_sheet.is_none_or(|s| !s.plot && !s.min_one_hp);
        let round_damage = results
            .iter()
            .filter_map(|(_, r)| r.damage.as_ref().map(|d| i64::from(d.total)))
            .sum::<i64>();
        let is_lethal = can_die && round_damage >= i64::from(target_hp);

        let defender_model = self
            .script
            .as_deref()
            .and_then(|s| s.animations.get(&a.target).cloned());
        let defender_simple = self.is_simple_creature(a.target);

        // Milestone D: reciprocal melee paired clip check (not with a mode:
        // the mode has its own clip).
        let recovery_end = self.reciprocal_round_end(a.target, actor);
        let pair_eligible = mode.is_none()
            && !self.is_dead(actor)
            && !self.is_dead(a.target)
            && matches!(attacker_wield, 1..=4)
            && matches!(defender_wield, 1..=4)
            && !self.is_staged(actor)
            && !self.is_staged(a.target)
            && self.held_pose(a.target).is_none()
            && recovery_end.is_some()
            && !self.combat.is_reaction_slot_busy(a.target, tick)
            && self.check_actor_busy(a.target).is_none()
            && !is_lethal;

        let mut selected_paired = false;
        if mode_clip.is_some() {
            self.combat.stats.mode_clips += 1;
        }
        let selected_animation = if let Some(clip) = ranged_clip {
            clip
        } else if let Some(clip) = mode_clip {
            clip
        } else if pair_eligible {
            let usable: Vec<u8> = (1..=ATTACK_VARIANTS)
                .filter(|k| {
                    let clip = format!("c{attacker_wield}a{k}");
                    attacker_model.as_ref().is_some_and(|m| m.contains(&clip))
                        && self
                            .combat
                            .animation_catalog
                            .select_reaction(
                                &clip,
                                defender_wield,
                                first_hit,
                                defender_model.as_deref(),
                                defender_simple,
                            )
                            .is_ok_and(|(clip, _, reason)| {
                                reason == crate::combat::animation::SelectionReason::Authored
                                    && defender_model
                                        .as_ref()
                                        .and_then(|m| m.length(&clip))
                                        .is_some_and(|length| {
                                            crate::script::animation::scaled_ticks(length, 1000)
                                                <= recovery_end.unwrap_or(now).saturating_sub(now)
                                        })
                            })
                })
                .collect();
            if usable.is_empty() {
                self.attack_timing(actor, weapon).0
            } else {
                selected_paired = true;
                self.combat.stats.paired_rounds += 1;
                // The family is the model's `c<w>a1..5`, not the subset that
                // fits this round.
                let family = (1..=ATTACK_VARIANTS)
                    .filter(|k| {
                        attacker_model
                            .as_ref()
                            .is_some_and(|m| m.contains(&format!("c{attacker_wield}a{k}")))
                    })
                    .count();
                let k = self.pick_attack_variant(actor, &usable, family);
                format!("c{attacker_wield}a{k}")
            }
        } else {
            self.attack_timing(actor, weapon).0
        };

        let (animation, anim_ticks, hit_events) = match attacker_model.as_ref() {
            Some(m) => {
                let length = m.length(&selected_animation);
                let ticks = length.map(|l| crate::script::animation::scaled_ticks(l, 1000));
                let hits: Vec<u64> = m
                    .event_times(&selected_animation, HIT_EVENT)
                    .into_iter()
                    .map(|t| crate::script::animation::scaled_ticks(t, 1000))
                    .collect();
                (selected_animation, ticks, hits)
            }
            None => (selected_animation, None, Vec::new()),
        };

        // When each attack lands. A clip with `hit` events carries the
        // attacks on them, in order, and spreads the rest over the round; a
        // ranged clip without one fires its discharge profile with one
        // distinct shot per roll (ADR-0022 amendments 11 and 12);
        // otherwise the first lands at the default tick and the rest spread.
        let n = results.len();
        let mut volley = None;
        let offsets: Vec<u64> = if !hit_events.is_empty() {
            self.combat.stats.hit_from_event += 1;
            rounds::spread_hits(&hit_events, n)
        } else if weapon.ranged {
            volley = self.schedule_volley(
                actor,
                a.target,
                Some(animation.as_str()),
                attacker_wield,
                mode_variant,
                n,
            );
            volley
                .as_ref()
                .map_or_else(|| rounds::spread_hits(&[], n), |v| v.hit_offsets.clone())
        } else {
            rounds::spread_hits(&[], n)
        };
        let offset = offsets.first().copied().unwrap_or(DEFAULT_HIT_TICK);
        let shot_ticks: Vec<Tick> = volley
            .as_ref()
            .map(|v| v.offsets.iter().map(|t| Tick(now + t)).collect())
            .unwrap_or_default();
        if anim_ticks.is_none() {
            self.combat.stats.animation_unavailable += 1;
        }
        // Keep the typed parts of each hit until it lands.
        self.combat.prune_typed(now);
        for (i, (spec, r)) in results.iter().enumerate() {
            if r.damage.is_some() && !r.typed.is_empty() {
                self.combat.typed_hits.push(TypedHit {
                    actor,
                    action: id,
                    off_hand: spec.off_hand,
                    due: now + offsets.get(i).copied().unwrap_or(offset),
                    parts: r.typed.clone(),
                });
            }
        }
        a.rounds = a.rounds.saturating_add(1);
        let damage_of =
            |r: &resolve::Resolution| r.damage.as_ref().map(|d| (d.total, d.damage_type));
        let round = RoundState {
            index: a.rounds,
            start: now,
            hit_tick: now + offset,
            end_tick: now + ROUND_TICKS - 1,
            visual_end_tick: Some(now.saturating_add(
                anim_ticks.unwrap_or(crate::script::animation::UNAVAILABLE_ANIMATION_TICKS),
            )),
            pending: damage_of(first),
            shot_off_hand: volley
                .as_ref()
                .and_then(|v| v.hands.first().copied().flatten()),
            extra: results
                .iter()
                .zip(offsets.iter())
                .skip(1)
                .enumerate()
                .map(|(i, ((spec, r), off))| PendingHit {
                    hit_tick: now + off,
                    pending: damage_of(r),
                    off_hand: spec.off_hand,
                    shot_off_hand: volley
                        .as_ref()
                        .and_then(|v| v.hands.get(i + 1).copied().flatten()),
                })
                .collect(),
            mode,
        };
        a.round = Some(round.clone());
        // A ranged shot's damage is submitted when the shot
        // leaves the barrel and then belongs to the world, not the round.
        if let Some(v) = &volley {
            for (i, (_, r)) in results.iter().enumerate() {
                let shot = v
                    .rolls
                    .get(i)
                    .and_then(|s| v.offsets.get(*s as usize))
                    .copied()
                    .unwrap_or(RANGED_FIRE_TICK);
                if r.damage.is_some() {
                    self.queue_job(
                        now + shot,
                        Job::RangedDischarge {
                            actor,
                            action: id,
                            round: round.index,
                            slot: u32::try_from(i).unwrap_or(u32::MAX),
                        },
                    );
                }
            }
        }
        // A bolt the defender sends back does its damage to the shooter.
        let flight = self
            .entities
            .get(&actor)
            .zip(self.entities.get(&a.target))
            .map_or(BOLT_FLIGHT_TICKS.0, |(from, to)| {
                ranged::bolt_flight_ticks(from.position, to.position)
            });
        for (i, (spec, r)) in results.iter().enumerate() {
            if r.returned.is_empty() {
                continue;
            }
            let hit_tick = now + offsets.get(i).copied().unwrap_or(offset);
            let hand = volley.as_ref().and_then(|v| v.hands.get(i).copied());
            self.queue_job(
                hit_tick.saturating_sub(flight).max(now),
                Job::DeflectedBolt {
                    bolt: Box::new(ranged::DeflectedBolt {
                        actor,
                        action: id,
                        round: Some(round.index),
                        target: a.target,
                        parts: r.returned.clone(),
                        off_hand: hand.flatten().unwrap_or(spec.off_hand),
                        hit_tick,
                        flight,
                    }),
                },
            );
        }
        let kind_of = |r: &resolve::Resolution| match (r.hit, r.critical, r.roll) {
            (false, _, _) if r.deflected => {
                if r.deflected_hard {
                    AttackResultKind::Deflected
                } else {
                    AttackResultKind::Parried
                }
            }
            (false, _, _) => AttackResultKind::Miss,
            (true, true, _) => AttackResultKind::Critical,
            (true, false, 20) => AttackResultKind::Automatic,
            (true, false, _) => AttackResultKind::Hit,
        };
        let extra_attacks = mode.map_or(0, |m| m.values(self.combat_traits()).extra_attacks);
        let stats = &mut self.combat.stats;
        stats.rounds += 1;
        for (i, (spec, r)) in results.iter().enumerate() {
            stats.attacks += 1;
            match kind_of(r) {
                AttackResultKind::Miss
                | AttackResultKind::Parried
                | AttackResultKind::Deflected => {
                    stats.misses += 1;
                }
                AttackResultKind::Critical => {
                    stats.hits += 1;
                    stats.criticals += 1;
                }
                _ => stats.hits += 1,
            }
            if spec.off_hand {
                stats.off_hand_attacks += 1;
            } else if i > 0 && i <= extra_attacks as usize {
                stats.mode_extra_attacks += 1;
            }
        }
        if let Some(m) = mode {
            bump(&mut stats.mode_rounds, &m.name());
        }
        let kind = kind_of(first);
        let until = round.end_tick.saturating_add(IN_COMBAT_TICKS);
        let target = a.target;
        // (ADR-0027 amendment 6) Whether this round opens a new engagement,
        // read before the records below change: the attacker was not
        // already fighting this target (it was not in combat, or its last
        // target was another). Further rounds of the same pair, and a
        // restarted attack action on the same target, are not new; two
        // attackers taking turns on one victim are each new only once.
        let new_engagement = !(self.in_combat(actor)
            && self.combatant(actor).and_then(|c| c.last_target) == Some(target));
        let leader_engages = new_engagement && self.control.leader() == Some(actor);
        let member_attacked = new_engagement && self.control.in_party(target);
        // (ADR-0022 amendment 36) Where the game replaces it at each
        // delivered strike, the weapon is set there, not here.
        let last_weapon = if self.game.traits().last_weapon_per_strike {
            None
        } else {
            Some(crate::items::equipped_weapon(self, actor))
        };
        {
            let c = self.combatant_mut(actor);
            c.last_target = Some(target);
            if let Some(w) = last_weapon {
                c.last_weapon = w;
            }
            c.last_result = Some(kind);
            c.combat_until = Some(until);
            c.fake_until = None;
        }
        // A physical attack is now its last attack action (`GetLastAttackAction`).
        if let Some(rec) = self.powers.casters.get_mut(&actor) {
            rec.last_action_cast = false;
        }
        {
            let c = self.combatant_mut(target);
            c.last_attacker = Some(actor);
            c.last_hostile_actor = Some(actor);
            c.combat_until = Some(c.combat_until.map_or(until, |u| u.max(until)));
            c.fake_until = None;
        }
        // The attack puts the party around both sides in
        // combat.
        self.party_join_combat(actor, target, until);
        self.party_join_combat(target, actor, until);
        // (66a) A mode's feat is the attacker's last combat feat.
        if let Some(m) = mode {
            self.ai.last_feat.insert(actor, m.feat);
        }

        // Milestone C: Defender reaction arbitration and selection, for the
        // round's first attack. A reaction that is part of a paired clip
        // starts with the exchange; every other one starts at the hit event
        // (B2 of the combat-feel review, ADR-0036 amendment 1).
        let (reaction_visual, skipped_reason) = match self.schedule_reaction_deflecting(
            ReactionOrigin::Combat,
            target,
            &animation,
            first_hit,
            offset,
            selected_paired,
            (weapon.ranged && first_deflected).then(|| {
                volley
                    .as_ref()
                    .and_then(|v| v.rolls.first().and_then(|s| v.offsets.get(*s as usize)))
                    .copied()
                    .unwrap_or(0)
            }),
        ) {
            Ok(rx) => (
                Some(CombatReactionVisual {
                    clip: rx.clip,
                    start_tick: rx.start_tick,
                    ticks: rx.ticks,
                    kind: rx.kind,
                }),
                None,
            ),
            Err(reason) => (None, Some(reason)),
        };
        let is_delayed_reaction = reaction_visual
            .as_ref()
            .is_some_and(|rx| rx.start_tick > tick);

        // Emit attacker animation
        self.out.push(CoreEvent::AnimationStarted {
            tick,
            entity: actor,
            animation: animation.clone(),
            looping: false,
            speed_milli: 1000,
            ticks: Some(
                anim_ticks.unwrap_or(crate::script::animation::UNAVAILABLE_ANIMATION_TICKS),
            ),
        });

        // Emit defender animation if scheduled and NOT delayed
        if let Some(ref rx) = reaction_visual
            && !is_delayed_reaction
        {
            self.out.push(CoreEvent::AnimationStarted {
                tick: rx.start_tick,
                entity: target,
                animation: rx.clip.clone(),
                looping: false,
                speed_milli: 1000,
                ticks: Some(rx.ticks),
            });
        }

        let mode_name = mode.map(|m| m.mode);
        for (i, ((spec, r), off)) in results.into_iter().zip(offsets.iter()).enumerate() {
            self.out.push(CoreEvent::AttackResolved {
                tick,
                action: id,
                attacker: actor,
                target,
                round: round.index,
                roll: r.roll,
                bonus: r.bonus,
                bonus_modifiers: spec.bonus,
                defence: r.defence,
                defence_modifiers: defence.clone(),
                hit: r.hit,
                threat: r.threat,
                confirm_roll: r.confirm_roll,
                critical: r.critical,
                damage: r.damage,
                weapon: spec.weapon.source,
                hit_tick: Tick(now + off),
                round_end: Tick(round.end_tick),
                shots: shot_ticks.clone(),
                roll_shot: volley.as_ref().and_then(|v| v.rolls.get(i).copied()),
                shot_hands: volley
                    .as_ref()
                    .map(|v| v.shot_hands.clone())
                    .unwrap_or_default(),
                attack: u32::try_from(i).unwrap_or(u32::MAX),
                off_hand: spec.off_hand,
                mode: mode_name,
                bolt_returns: !r.returned.is_empty(),
            });
        }

        self.out.push(CoreEvent::CombatRoundVisual {
            tick,
            action: id,
            attacker: actor,
            target,
            round: round.index,
            attacker_wield,
            defender_wield,
            attack_clip: animation,
            attack_ticks: anim_ticks
                .unwrap_or(crate::script::animation::UNAVAILABLE_ANIMATION_TICKS),
            hit_tick: Tick(round.hit_tick),
            reaction: reaction_visual,
            skipped_reaction_reason: skipped_reason,
            paired: selected_paired,
        });

        self.queue_assault_hook(target, ScriptHook::Attacked, Some(actor));
        // The other members that already see the foe are told again
        // (the engagement re-notice, ADR-0027 amendment 6).
        if member_attacked {
            self.renotice_engagement(target, actor);
        }
        if leader_engages {
            self.renotice_engagement(actor, target);
        }
        // A hit whose `hit` event is at the very start lands in this step.
        if offsets.contains(&0)
            && let Some(mut round) = a.round.clone()
        {
            let knocks = self.power_mode_knocks(actor);
            let mut due = Vec::new();
            if round.hit_tick == now
                && let Some(hit) = round.pending.take()
            {
                due.push((
                    hit.0,
                    hit.1,
                    false,
                    rounds::strike_mode(&round, knocks),
                    true,
                ));
            }
            for extra in &mut round.extra {
                if extra.hit_tick == now
                    && let Some(hit) = extra.pending.take()
                {
                    due.push((hit.0, hit.1, extra.off_hand, None, false));
                }
            }
            a.round = Some(round);
            for (amount, damage_type, off_hand, stun, first) in due {
                if !self.land_hit(actor, id, target, amount, damage_type, off_hand) {
                    continue;
                }
                if let Some(mode) = stun {
                    self.apply_mode_strike(actor, target, mode);
                }
                if first {
                    self.apply_echani_strike(actor, target);
                }
            }
        }
    }

    /// Chooses and books a defender reaction (ADR-0036 decisions 3, 4 and
    /// amendment 1): `target` is arbitrated against (dead, staged, busy),
    /// the clip is `attack_clip`'s authored one or the generic one, and the
    /// defender's visual slot is reserved from now until the clip ends.
    ///
    /// The reaction starts now when it is authored for a paired clip
    /// (`paired`) or when `hit_offset` is 0; otherwise it waits for the hit,
    /// `hit_offset` ticks from now, in the pending list that
    /// [`Self::combat_reaction_phase`] starts. The caller emits the
    /// `AnimationStarted` of a reaction that starts now (`start_tick` equal
    /// to the current tick). `hit` is whether the blow lands (a damage
    /// reaction) or not (a dodge or parry).
    pub(crate) fn schedule_reaction(
        &mut self,
        origin: ReactionOrigin,
        target: EntityId,
        attack_clip: &str,
        hit: bool,
        hit_offset: u64,
        paired: bool,
    ) -> Result<ScheduledReaction, ReactionSkippedReason> {
        self.schedule_reaction_deflecting(
            origin,
            target,
            attack_clip,
            hit,
            hit_offset,
            paired,
            None,
        )
    }

    /// [`Self::schedule_reaction`] for an attack that may be a deflected bolt.
    /// `deflect` is `Some(earliest)` for a ranged attack the
    /// defender deflected, `earliest` being the tick offset the bolt leaves the
    /// barrel. The defender's pose then starts [`DEFLECT_LEAD_TICKS`] before the
    /// bolt arrives, never before now or the shot.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn schedule_reaction_deflecting(
        &mut self,
        origin: ReactionOrigin,
        target: EntityId,
        attack_clip: &str,
        hit: bool,
        hit_offset: u64,
        paired: bool,
        deflect: Option<u64>,
    ) -> Result<ScheduledReaction, ReactionSkippedReason> {
        let tick = self.tick();
        let outcome =
            self.arbitrate_reaction(origin, target, attack_clip, hit, tick, deflect.is_some());
        let key = |what: &str| format!("{}:{what}", origin.name());
        let rx = match outcome {
            Ok(rx) => rx,
            Err(reason) => {
                let what = format!("skipped_{}", format!("{reason:?}").to_ascii_lowercase());
                *self.combat.stats.reactions.entry(key(&what)).or_insert(0) += 1;
                return Err(reason);
            }
        };
        let (start_tick, delayed) = match (deflect, rx.reason) {
            (Some(earliest), _) => {
                let offset = hit_offset
                    .saturating_sub(DEFLECT_LEAD_TICKS)
                    .max(earliest.min(hit_offset));
                (Tick(tick.0.saturating_add(offset)), offset > 0)
            }
            (None, crate::combat::animation::SelectionReason::Authored) if paired => (tick, false),
            (None, _) => (Tick(tick.0.saturating_add(hit_offset)), hit_offset > 0),
        };
        let end_tick = Tick(start_tick.0.saturating_add(rx.ticks));
        self.combat.active_reactions.insert(target, end_tick);
        if delayed {
            self.combat.pending_reactions.push(PendingReaction {
                entity: target,
                clip: rx.clip.clone(),
                start_tick,
                ticks: rx.ticks,
            });
        }
        let what = if delayed { "delayed" } else { "started" };
        *self.combat.stats.reactions.entry(key(what)).or_insert(0) += 1;
        Ok(ScheduledReaction {
            clip: rx.clip,
            kind: rx.kind,
            start_tick,
            ticks: rx.ticks,
        })
    }

    /// The arbitration and the clip choice of [`Self::schedule_reaction`],
    /// without booking anything.
    fn arbitrate_reaction(
        &self,
        origin: ReactionOrigin,
        target: EntityId,
        attack_clip: &str,
        hit: bool,
        tick: Tick,
        deflect: bool,
    ) -> Result<Chosen, ReactionSkippedReason> {
        if self.is_dead(target) {
            return Err(ReactionSkippedReason::Dead);
        }
        if self.is_staged(target) {
            return Err(ReactionSkippedReason::Staged);
        }
        // A party member shows no hit reaction during a
        // conversation; reported as `Staged`, the conversation's reason.
        if self.party_shielded(target) {
            return Err(ReactionSkippedReason::Staged);
        }
        // the held pose wins over a reaction (a flinch would end it).
        if self.held_pose(target).is_some() {
            return Err(ReactionSkippedReason::BusyReactionActive);
        }
        if self.combat.is_reaction_slot_busy(target, tick) {
            return Err(ReactionSkippedReason::BusyReactionActive);
        }
        if let Some(busy) = self.check_actor_busy(target) {
            return Err(busy);
        }
        let defender_wield = self.combat_wield(target);
        let defender_model = self
            .script
            .as_deref()
            .and_then(|s| s.animations.get(&target).cloned());
        // A scripted blow that lands takes the table's ready or parry
        // response, not a damage flinch, whatever damage the script asks for.
        // A table with no such
        // mapping keeps the damage reaction.
        let mapped_response = (origin == ReactionOrigin::Cutscene && hit)
            .then(|| {
                self.combat.animation_catalog.select_scripted_hit_reaction(
                    attack_clip,
                    defender_wield,
                    defender_model.as_deref(),
                )
            })
            .flatten();
        let deflection = (deflect && matches!(defender_wield, 2..=4)).then(|| {
            self.combat.animation_catalog.select_deflection(
                attack_clip,
                defender_wield,
                defender_model.as_deref(),
            )
        });
        let (clip, kind, reason) = match mapped_response.or(deflection.flatten()) {
            Some(chosen) => chosen,
            None => self.combat.animation_catalog.select_reaction(
                attack_clip,
                defender_wield,
                hit,
                defender_model.as_deref(),
                self.is_simple_creature(target),
            )?,
        };
        let ticks = defender_model
            .as_ref()
            .and_then(|m| m.length(&clip))
            .map_or(crate::script::animation::UNAVAILABLE_ANIMATION_TICKS, |l| {
                crate::script::animation::scaled_ticks(l, 1000)
            });
        Ok(Chosen {
            clip,
            kind,
            reason,
            ticks,
        })
    }

    /// `GetLastWeaponUsed` where the game replaces it at each delivered
    /// strike (`GameTraits::last_weapon_per_strike`): the weapon in the
    /// strike's hand, none for an unarmed strike (ADR-0022 amendment 36).
    pub(crate) fn note_strike_weapon(&mut self, actor: EntityId, off_hand: bool) {
        if !self.game.traits().last_weapon_per_strike {
            return;
        }
        let weapon = if off_hand {
            self.items
                .store
                .equipped(actor, crate::items::slots::LEFT_WEAPON)
        } else {
            crate::items::equipped_weapon(self, actor)
        };
        self.combatant_mut(actor).last_weapon = weapon;
    }

    /// Lands one hit of the attack; whether it did (a hit on the dead, or one a
    /// conversation withholds, does not).
    fn land_hit(
        &mut self,
        actor: EntityId,
        id: ActionId,
        target: EntityId,
        amount: i32,
        damage_type: i32,
        off_hand: bool,
    ) -> bool {
        if !self.entities.contains_key(&target) || self.is_dead(target) {
            self.combat.stats.hits_dropped += 1;
            return false;
        }
        // A party member's round already under way when
        // a conversation began does not land its hit. One at a door or a
        // placeable does (ADR-0012 amendment 36): the object's own script may
        // talk at every blow, and no blow would ever count.
        let at_object = self
            .entities
            .get(&target)
            .is_some_and(|e| matches!(e.kind, EntityKind::Door | EntityKind::Placeable));
        if !at_object && self.party_shielded(actor) {
            bump(&mut self.combat.stats.conversation_party, "hit_withheld");
            return false;
        }
        self.note_strike_weapon(actor, off_hand);
        let parts = self.hit_parts(actor, id, off_hand, amount, damage_type);
        let power = self.weapon_damage_power(actor, off_hand);
        let _ = self.apply_damage_parts(
            target,
            Some(actor),
            &parts,
            power,
            cotoroid_protocol::DamageCause::Attack(id),
        );
        // The on-hit properties of the weapon of the
        // hand that struck are tried after the damage, whether or not the
        // target lived.
        self.apply_on_hit_properties(actor, target, off_hand);
        true
    }

    fn end_round(&mut self, actor: EntityId, id: ActionId, a: &mut AttackAction, index: u32) {
        let tick = self.tick();
        a.round = None;
        self.out.push(CoreEvent::CombatRoundEnded {
            tick,
            action: id,
            actor,
            target: a.target,
            round: index,
        });
        self.queue_hook(actor, ScriptHook::EndRound);
    }

    /// (ADR-0036) Prunes expired reaction reservations and activates due pending reactions.
    pub(crate) fn combat_reaction_phase(&mut self) {
        let current_tick = self.tick();
        self.combat
            .active_reactions
            .retain(|_, &mut end_tick| current_tick < end_tick);

        if self.combat.pending_reactions.is_empty() {
            return;
        }

        let mut due = Vec::new();
        self.combat.pending_reactions.retain(|p| {
            if p.start_tick <= current_tick {
                due.push(p.clone());
                false
            } else {
                true
            }
        });

        for rx in due {
            if self.is_dead(rx.entity) {
                self.combat.active_reactions.remove(&rx.entity);
                continue;
            }
            if self.is_staged(rx.entity) {
                self.combat.active_reactions.remove(&rx.entity);
                continue;
            }
            if self.held_pose(rx.entity).is_some() {
                self.combat.active_reactions.remove(&rx.entity);
                continue;
            }
            if self.check_actor_busy(rx.entity).is_some() {
                self.combat.active_reactions.remove(&rx.entity);
                continue;
            }

            self.out.push(CoreEvent::AnimationStarted {
                tick: current_tick,
                entity: rx.entity,
                animation: rx.clip,
                looping: false,
                speed_milli: 1000,
                ticks: Some(rx.ticks),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_round_takes_180_ticks() {
        assert_eq!(ROUND_TICKS, 180);
        assert_eq!(DEFAULT_HIT_TICK, 90);
        assert_eq!(IN_COMBAT_TICKS, 480);
        assert_eq!(
            ROUND_TICKS * 1000 / u64::from(crate::world::TICK_RATE_HZ),
            3000
        );
    }

    #[test]
    fn reach_is_ground_distance() {
        let a = Position::new(0, 0, 0);
        assert!(within(a, Position::new(2_000, 0, 9_999), 2_000));
        assert!(!within(a, Position::new(2_000, 1, 0), 2_000));
        assert!(within(a, a, 0));
    }
}
