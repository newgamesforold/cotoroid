// SPDX-License-Identifier: GPL-3.0-or-later

//! Script-side world state: per-object data, locals, globals, the job queue,
//! engine-structure tables and counters (ADR-0012).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use cotoroid_ncs::vm::{Continuation, ScriptString};
use cotoroid_protocol::{
    ActionId, EntityId, EntityKind, Facing, Position, ScriptHook, ScriptObject, ScriptSource,
};
use serde::{Deserialize, Serialize};

use super::animation::{AnimationCounters, ModelAnimations};
use super::engine::ScriptEngine;
use super::{ScriptConfig, ScriptStats};
use crate::dialogue::{DialogueLibrary, DialogueState, DialogueStats};
use crate::geometry::Point2;

/// The local variables of one script object. How many a script may use is
/// the game's (`GameTraits::local_booleans`, `local_numbers`; ADR-0012
/// section 6 and amendment 29): the declarations in `nwscript.nss` name
/// narrower ranges than the original's saves hold and its scripts use
/// ([`super::ScriptStats::local_number_beyond_declared`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Locals {
    /// Boolean `i` is bit `i`, for 0 to 127.
    pub booleans: u128,
    /// Booleans 128 to 159 (KotOR II only), bit `i - 128`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub booleans_high: u32,
    /// Numbers by index (absent = 0), signed bytes.
    pub numbers: BTreeMap<u8, i8>,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_zero(v: &u32) -> bool {
    *v == 0
}

impl Locals {
    /// The locals an `SWVarTable` holds. A table is as long as its game's.
    pub(crate) fn from_table(t: &cotoroid_formats::scripthooks::SwVarTable) -> Self {
        let mut l = Self::default();
        for i in 0..t.boolean_words.len() * 32 {
            if t.boolean(i)
                && let Ok(i) = i32::try_from(i)
            {
                l.set_boolean(i, true);
            }
        }
        for (i, v) in t.numbers.iter().enumerate() {
            if *v != 0
                && let Ok(i) = u8::try_from(i)
            {
                l.numbers.insert(i, i8::from_le_bytes([*v]));
            }
        }
        l
    }

    /// Boolean `i`; false for an index there is no bit for.
    #[must_use]
    pub fn boolean(&self, i: i32) -> bool {
        match i {
            0..128 => self.booleans >> i & 1 == 1,
            128..160 => self.booleans_high >> (i - 128) & 1 == 1,
            _ => false,
        }
    }

    /// Sets boolean `i`; nothing for an index there is no bit for.
    pub fn set_boolean(&mut self, i: i32, on: bool) {
        match i {
            0..128 => {
                let bit = 1_u128 << i;
                self.booleans = if on {
                    self.booleans | bit
                } else {
                    self.booleans & !bit
                };
            }
            128..160 => {
                let bit = 1_u32 << (i - 128);
                self.booleans_high = if on {
                    self.booleans_high | bit
                } else {
                    self.booleans_high & !bit
                };
            }
            _ => {}
        }
    }
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_false(v: &bool) -> bool {
    !*v
}

/// One queued action of an object's action queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    /// `ActionDoCommand`: run the continuation with the owner as
    /// `OBJECT_SELF` when it reaches the front.
    DoCommand(Box<Continuation>),
    /// `ActionWait`: complete after this many more ticks at the front.
    Wait {
        /// Ticks left.
        ticks_left: u64,
    },
    /// `ActionMoveToObject` / `ActionMoveToLocation`.
    MoveTo {
        /// Where to go.
        goal: MoveGoal,
        /// Stop within this ground distance of the goal (mm).
        range_mm: i64,
        /// The path was planned (the move is under way).
        started: bool,
        /// A forced move (`ActionForceMoveTo*`, ADR-0012 amendment 5): the
        /// ticks left before the subject is placed at the goal. `None` for an
        /// ordinary move.
        #[serde(default)]
        force_ticks_left: Option<u64>,
        /// The script's `bRun` was false: the path is walked. Left out while
        /// false, so a running move saves as it did before.
        #[serde(default, skip_serializing_if = "is_false")]
        walk: bool,
    },
    /// `ActionMoveAwayFromObject` (ADR-0012 amendment 5): when it reaches the
    /// front, the subject walks to the point `range_mm` from `from`, on the
    /// line from `from` through the subject (it ends at once when the
    /// subject is already that far away).
    MoveAway {
        /// The object to get away from.
        from: ScriptObject,
        /// The distance to put between the two (mm).
        range_mm: i64,
        /// The script's `bRun` was false (as `MoveTo`).
        #[serde(default, skip_serializing_if = "is_false")]
        walk: bool,
    },
    /// `ActionJumpToLocation` / `ActionJumpToObject`.
    JumpTo {
        /// Where to jump.
        goal: MoveGoal,
        /// Facing after the jump (`None`: unchanged).
        facing: Option<Facing>,
    },
    /// `ActionPlayAnimation` (ADR-0012 amendment 1): starts the animation
    /// when it first reaches the front of the queue, then holds the queue for
    /// the animation's duration.
    Animate {
        /// The `ANIMATION_*` constant.
        animation: i32,
        /// Playback speed in thousandths (1000 is normal).
        speed_milli: u32,
        /// The script's duration argument in ticks: negative for "until the
        /// next animation", zero when not given.
        duration_ticks: i64,
        /// Steps left once started (`None`: not started).
        ticks_left: Option<u64>,
    },
    /// `ActionStartConversation` (ADR-0018): when it reaches the front, the
    /// owner's conversation with the target is requested (or the target's
    /// dialogue hook fires).
    StartConversation {
        /// The object addressed (`OBJECT_INVALID` when stale).
        target: Option<ScriptObject>,
        /// The DLG resref the script named (lowercase; empty: the owner's
        /// own `Conversation` field).
        dialogue: String,
        /// `bUseLeader`: address the party leader instead of a party member.
        use_leader: bool,
        /// An entry script queued it (the run had an entering object): the
        /// main character takes the place of a companion that leads
        /// (ADR-0027 amendment 33).
        #[serde(default, skip_serializing_if = "is_false")]
        scene: bool,
    },
    /// `ActionPauseConversation` (`true`) / `ActionResumeConversation`
    /// (`false`).
    PauseConversation(bool),
    /// An approach-and-act interaction (ADR-0020; `Interact`,
    /// `ActionOpenDoor`, `ActionCloseDoor`, `ActionInteractObject`).
    Interact(crate::interact::InteractAction),
    /// An item action (ADR-0025; `ActionEquipItem`, `ActionUnequipItem`,
    /// `ActionGiveItem`, `ActionTakeItem`, `ActionEquipMostDamaging*`).
    Item(crate::items::ItemAction),
    /// (ADR-0022) An attack: the approach into weapon reach, then combat
    /// rounds until the target dies (`Attack`, `ActionAttack`).
    Attack(crate::combat::AttackAction),
    /// (ADR-0028) A Force power cast: the approach into the power's range,
    /// then the cast (`ActionCastSpellAt*`, a power talent).
    Cast(crate::powers::CastAction),
    /// `ActionRandomWalk` (ADR-0012 amendment 11): strolls to random reachable
    /// points near the owner, one leg after another, until a later action is
    /// queued behind it or the queue is cleared.
    RandomWalk(super::random_walk::RandomWalk),
    /// `ActionFollowOwner`: follows the puppet's owner
    /// until within range (`script/follow_owner.rs`).
    FollowOwner(super::follow_owner::FollowOwner),
    /// `ActionForceFollowObject` (ADR-0012 amendment 46): follows an object
    /// until the queue is cleared (`script/follow_object.rs`).
    FollowObject(super::follow_object::FollowObject),
    /// (ADR-0042) A skill attempt: the approach, then the skill.
    Skill(crate::use_actions::SkillAction),
    /// A short action that does its work when it reaches the
    /// front of the queue and ends at once: `ActionSurrenderToEnemies`,
    /// `ActionLockObject`, `ActionBarkString`.
    Quick(QuickAct),
}

/// What a [`Action::Quick`] does at the front of the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QuickAct {
    /// `ActionSurrenderToEnemies` / `SurrenderRetainBuffs` as an action.
    Surrender,
    /// `ActionLockObject`: the target is locked.
    Lock(cotoroid_protocol::EntityId),
    /// `ActionBarkString`: the owner barks the string reference.
    Bark(i32),
}

impl Action {
    /// A stable name for the kind of an action (counters, the debug
    /// section's `actions.recent`).
    #[must_use]
    pub const fn kind_name(&self) -> &'static str {
        match self {
            Self::DoCommand(_) => "do_command",
            Self::Wait { .. } => "wait",
            Self::MoveTo { .. } => "move_to",
            Self::MoveAway { .. } => "move_away",
            Self::JumpTo { .. } => "jump_to",
            Self::Animate { .. } => "animate",
            Self::StartConversation { .. } => "start_conversation",
            Self::PauseConversation(_) => "pause_conversation",
            Self::Interact(_) => "interact",
            Self::Item(_) => "item",
            Self::Attack(_) => "attack",
            Self::Cast(_) => "cast",
            Self::Skill(_) => "skill",
            Self::RandomWalk(_) => "random_walk",
            Self::FollowOwner(_) => "follow_owner",
            Self::FollowObject(_) => "follow_object",
            Self::Quick(_) => "quick",
        }
    }

    /// Whether a started action in this state is *committed*: a steer does
    /// not cancel it once it has begun (ADR-0015 decision 3). An attack is
    /// committed while one of its combat rounds is in progress (owner
    /// decision, ADR-0022 decision 3), and a cast once it has started
    /// (ADR-0028): a steer waits for the round or the cast to end.
    /// Their approaches are not committed, and no other kind is
    /// (`DoCommand`, `Wait`, `MoveTo`, `JumpTo`, `Animate`, conversations,
    /// interactions), so a steer cancels them, as `MoveIntent` does. Pinned
    /// by `no_present_action_kind_is_committed`, the combat tests and the
    /// power tests.
    #[must_use]
    pub const fn is_committed(&self) -> bool {
        match self {
            Self::Attack(a) => a.round.is_some(),
            Self::Cast(c) => c.round.is_some(),
            Self::DoCommand(_)
            | Self::Wait { .. }
            | Self::MoveTo { .. }
            | Self::MoveAway { .. }
            | Self::JumpTo { .. }
            | Self::Animate { .. }
            | Self::StartConversation { .. }
            | Self::PauseConversation(_)
            | Self::Interact(_)
            | Self::Item(_)
            | Self::Skill(_)
            | Self::Quick(_)
            | Self::FollowOwner(_)
            | Self::FollowObject(_)
            | Self::RandomWalk(_) => false,
        }
    }
}

/// One entry of an action queue: the action and its identity (ADR-0015
/// decision 2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueuedAction {
    /// The id, from the world's action counter.
    pub id: ActionId,
    /// The action.
    pub action: Action,
    /// The action reached the front of its queue and the action phase
    /// stepped it at least once.
    pub started: bool,
    /// The player ordered it: a frontend command queued it, not a script
    /// (`GetUserActionsPending`, ADR-0022 amendment 31). Left out while `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub user: bool,
}

/// Whether an accepted non-`Stop` steer cancels this queued action (ADR-0015
/// decision 3): an action that has not started is
/// always cancelled; a started one is cancelled unless its kind is committed
/// ([`Action::is_committed`]). The one place the rule is expressed.
#[must_use]
pub fn steer_cancels(queued: &QueuedAction) -> bool {
    !queued.started || !queued.action.is_committed()
}

/// Whether a clear of the actions (`ClearAllActions`, `CancelCombat`, a
/// surrender) leaves `queued` where it is: the use of an item that has begun.
/// It still takes effect, is paid for and holds
/// its user to its end. A thrown item is not in that rule, nor
/// is a Force power; an instant or fake cast is no use.
#[must_use]
pub fn clear_keeps(queued: &QueuedAction) -> bool {
    match &queued.action {
        Action::Cast(c) => {
            queued.started
                && c.item.is_some()
                && !c.flags.instant
                && !c.flags.fake
                && c.round
                    .is_some_and(|r| r.release_tick.is_none() && !r.released)
        }
        _ => false,
    }
}

/// The goal of a movement action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MoveGoal {
    /// A fixed point.
    Point(Position),
    /// An object's position (read when the action starts).
    Object(ScriptObject),
}

/// Per-object script data. Entities, the module and the area each have one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjState {
    /// The tag, as stored.
    pub tag: String,
    /// Scripts per fired hook (only hooks whose script is loaded).
    pub hooks: BTreeMap<ScriptHook, String>,
    /// Locals.
    pub locals: Locals,
    /// The action queue, front first.
    pub actions: VecDeque<QueuedAction>,
    /// Whether new actions may be queued (and the queue cleared).
    pub commandable: bool,
    /// `Plot` (plain data until combat exists).
    pub plot: bool,
    /// `Min1HP` (plain data until combat exists).
    pub min_one_hp: bool,
    /// `Locked` (doors, placeables).
    pub locked: bool,
    /// Created by an encounter (ADR-0053).
    pub encounter_creature: bool,
    /// The object's own conversation (`Conversation` field, lowercase).
    #[serde(default)]
    pub conversation: Option<String>,
    /// `SetIsDestroyable`: what a script said about the creature's corpse
    /// (ADR-0012 amendment 5). The body fade reads `destroyable`
    /// (ADR-0025 amendment 6, `crate::corpse`); the other two flags are kept
    /// and read by nothing.
    #[serde(default)]
    pub corpse: Option<CorpseFlags>,
    /// The last object a `MoveTo` of this object aimed at
    /// (`GetAttemptedMovementTarget`, ADR-0012 amendment 5).
    #[serde(default)]
    pub last_move_target: Option<ScriptObject>,
    /// `SetEncounterActive(FALSE)`, or an encounter placed
    /// inactive: its polygon fires no hook. Left out while `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub encounter_inactive: bool,
    /// `SetMapPinEnabled`: what a script said; nothing reads it
    /// yet. Left out while a script has not set it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_pin_enabled: Option<bool>,
    /// `SetHealTarget` (KotOR II; PROVISIONAL): the creature's
    /// heal target; nothing reads it but `GetHealTarget`. Left out while unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heal_target: Option<EntityId>,
}

/// What `SetIsDestroyable` set (ADR-0012 amendment 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CorpseFlags {
    /// The creature fades out on death (`FALSE`: it stays as a corpse).
    pub destroyable: bool,
    /// It can be raised by resurrection.
    pub raiseable: bool,
    /// It can be selected after death.
    pub selectable_when_dead: bool,
}

impl ObjState {
    /// A commandable object with this tag.
    #[must_use]
    pub fn new(tag: String) -> Self {
        Self {
            tag,
            commandable: true,
            ..Self::default()
        }
    }
}

/// Global variables declared by `globalcat.2da`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Globals {
    /// `GLOBALNUMBER` values by lowercase name (signed bytes: the K1
    /// declaration of `SetGlobalNumber` gives "-128 to +127").
    pub numbers: BTreeMap<String, i8>,
    /// `GLOBALBOOLEAN` values by lowercase name.
    pub booleans: BTreeMap<String, bool>,
    /// `GLOBALSTRING` values by lowercase name (if the catalogue has any).
    pub strings: BTreeMap<String, ScriptString>,
    /// Locations stored by `SetGlobalLocation`, by lowercase name. Only names a
    /// script has stored are here (the catalogue's location rows are not
    /// pre-filled), so a world that never stored one saves the same bytes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub locations: BTreeMap<String, LocationValue>,
    /// Accesses of names the catalogue does not declare for that type, by
    /// lowercase name (reads return the default, writes are ignored).
    pub undeclared: BTreeMap<String, u64>,
}

/// A location value (engine structure `location`): position and facing in
/// the single loaded area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct LocationValue {
    /// X (mm).
    pub x_mm: i64,
    /// Y (mm).
    pub y_mm: i64,
    /// Z (mm).
    pub z_mm: i64,
    /// Facing.
    pub facing: u16,
}

impl LocationValue {
    /// The position.
    #[must_use]
    pub const fn position(&self) -> Position {
        Position::new(self.x_mm, self.y_mm, self.z_mm)
    }
}

/// An event value (engine structure `event`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum EventValue {
    /// `EventUserDefined(n)`.
    UserDefined(i32),
}

/// An interning table for engine structures: equal values share one
/// handle (`1..`), so handle equality is value equality. Handle 0 is the
/// default-constructed value (ADR-0011).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Interner<T: Ord + Clone> {
    values: Vec<T>,
    index: BTreeMap<T, u64>,
}

impl<T: Ord + Clone> Default for Interner<T> {
    fn default() -> Self {
        Self {
            values: Vec::new(),
            index: BTreeMap::new(),
        }
    }
}

impl<T: Ord + Clone> Interner<T> {
    /// The handle of `value`, adding it when new.
    pub fn intern(&mut self, value: T) -> u64 {
        if let Some(h) = self.index.get(&value) {
            return *h;
        }
        self.values.push(value.clone());
        let h = self.values.len() as u64;
        self.index.insert(value, h);
        h
    }

    /// The value of a handle (`None` for 0 and unknown handles).
    #[must_use]
    pub fn get(&self, handle: u64) -> Option<&T> {
        let i = usize::try_from(handle.checked_sub(1)?).ok()?;
        self.values.get(i)
    }

    /// Number of distinct values.
    #[must_use]
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// No values.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

/// Event data of a hook run, read by `GetEnteringObject`,
/// `GetExitingObject` and `GetUserDefinedEventNumber`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventData {
    /// The entering object (area/trigger `OnEnter`, module `OnClientEnter`).
    pub entering: Option<ScriptObject>,
    /// The exiting object (`OnExit`).
    pub exiting: Option<ScriptObject>,
    /// The user-defined event number (`OnUserDefined`).
    pub user_event: Option<i32>,
    /// The object that addressed a creature's dialogue hook
    /// (`GetLastSpeaker`, ADR-0018).
    #[serde(default)]
    pub speaker: Option<ScriptObject>,
    /// The perception event of an `OnPerception` run (`GetLastPerceived`,
    /// `GetLastPerception*`; ADR-0024).
    #[serde(default)]
    pub perceived: Option<crate::perception::Perceived>,
    /// The item event of an `OnAcquireItem`, `OnUnAcquireItem` or
    /// `OnInvDisturbed` run (`GetModuleItem*`, `GetInventoryDisturb*`;
    /// ADR-0025 amendment 1).
    #[serde(default)]
    pub item: Option<crate::items::ItemEvent>,
    /// The number of the listen pattern a spoken string matched
    /// (`GetListenPatternNumber`; a shout delivered to a listener).
    #[serde(default)]
    pub listen_pattern: Option<i32>,
    /// The spell context of a power's impact script, or the
    /// `EventSpellCastAt` of an `OnSpellCastAt` run (ADR-0028).
    #[serde(default)]
    pub spell: Option<crate::powers::SpellEvent>,
    /// The item event of the module's item-activation hook run
    /// (`GetItemActivated`, `GetItemActivator`, `GetItemActivatedTarget`;
    /// ADR-0030).
    #[serde(default)]
    pub activation: Option<crate::use_actions::ActivationEvent>,
    /// Who attacked or hurt whom, of an `OnAttacked` or `OnDamaged` run
    /// (`GetLastAttacker`, `GetLastDamager`, `GetLastHostileActor`;
    /// ADR-0022 amendment 34).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assault: Option<Assault>,
}

/// The attack or damage an `OnAttacked` or `OnDamaged` run answers. Two
/// creatures that strike one target on the same tick queue two runs; each
/// run reads its own attacker here, not whoever struck last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assault {
    /// The creature or object struck: the owner of the hook.
    pub victim: cotoroid_protocol::EntityId,
    /// Who struck it.
    pub source: cotoroid_protocol::EntityId,
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

impl Job {
    /// A plain destroy: no fade shown (traps, internal callers).
    #[must_use]
    pub const fn destroy(entity: EntityId) -> Self {
        Self::Destroy {
            entity,
            fade: false,
            hold_ticks: 0,
        }
    }
}

/// A queued piece of work (ADR-0012 section 3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Job {
    /// Fire `hook` on `owner`.
    Hook {
        /// The object the hook belongs to.
        owner: ScriptObject,
        /// Which hook.
        hook: ScriptHook,
        /// Its event data.
        data: EventData,
    },
    /// A heartbeat of `owner`; re-queues itself one period later.
    Heartbeat {
        /// The object.
        owner: ScriptObject,
    },
    /// Run a `DelayCommand` or `AssignCommand` continuation.
    Continuation {
        /// `OBJECT_SELF` of the run.
        caller: ScriptObject,
        /// `Delay` or `Assign`.
        source: ScriptSource,
        /// The continuation.
        continuation: Box<Continuation>,
        /// The entering object carried from an area or module entry script
        /// (ADR-0012 amendment 19): the resumed script
        /// reads it from `GetEnteringObject`. Nothing else of the creating
        /// run's event data is kept. A job saved before this field existed
        /// carries none and saves the same.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        entering: Option<ScriptObject>,
    },
    /// Destroy an entity (`DestroyObject`).
    Destroy {
        /// The entity.
        entity: EntityId,
        /// `DestroyObject` without `bNoFade`: the frontend is told to fade a
        /// copy out. A job saved before this field existed has no flag and
        /// reads `false` (the object vanishes, as it did then).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        fade: bool,
        /// `fDelayUntilFade` in ticks (0: fade at once).
        #[serde(default, skip_serializing_if = "is_zero_u64")]
        hold_ticks: u64,
    },
    /// Destroy a spent item once the activation hook that was queued before
    /// this job has run (ADR-0030).
    DestroyItem {
        /// The item.
        item: crate::items::ItemId,
    },
    /// A mine attached to a lock goes off (ADR-0030
    /// amendment 27).
    LockBlast {
        /// Who attached it.
        actor: EntityId,
        /// The locked door or container.
        target: EntityId,
        /// The mine's row of `traps.2da`.
        trap_type: i32,
    },
    /// A door a mine unlocked opens.
    BlastedDoorOpens {
        /// Who attached the mine.
        actor: EntityId,
        /// The door.
        door: EntityId,
    },
    /// The body of a creature that died fades (ADR-0025 amendment 6): the
    /// rule is tested when the job falls due, not when it is queued.
    Fade {
        /// The creature.
        entity: EntityId,
    },
    /// A released thrown item lands: the blast
    /// runs on the scheduled tick whatever the thrower has done since.
    GrenadeImpact {
        /// The thrower.
        actor: EntityId,
        /// The throw's action.
        action: cotoroid_protocol::ActionId,
        /// The cast, with its released round.
        cast: Box<crate::powers::CastAction>,
    },
    /// A shot of a ranged round leaves the barrel: the
    /// damage it carries is submitted from the attacker's round to a
    /// [`Job::RangedDamage`], unless the round ended first.
    RangedDischarge {
        /// The shooter.
        actor: EntityId,
        /// The attack action.
        action: cotoroid_protocol::ActionId,
        /// The round of the action.
        round: u32,
        /// The attack of the round: 0 the first, then the extra ones in order.
        slot: u32,
    },
    /// Submitted ranged damage arrives: it lands when due
    /// whatever the shooter has done since, on a target that can still take it.
    RangedDamage {
        /// The shooter.
        actor: EntityId,
        /// The attack action (the damage cause).
        action: cotoroid_protocol::ActionId,
        /// The target.
        target: EntityId,
        /// Damage amount.
        amount: i32,
        /// Damage type.
        damage_type: i32,
        /// Struck by the off hand.
        off_hand: bool,
        /// The hand of the shot, from its profile's hand
        /// mask; the blow is attributed to that hand's weapon. Left out when
        /// the profile has no mask.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shot_off_hand: Option<bool>,
        /// The shot is the first attack of a Critical Strike or
        /// Sniper Shot round (when it lands it asks the mode stun), or a
        /// critical hit of a Power Blast that can knock down. Left out when none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode_stun: Option<cotoroid_protocol::AttackMode>,
    },
    /// A bolt its defender sends back, on its way out: it leaves the barrel,
    /// then meets the defender (ADR-0022 amendment 42).
    DeflectedBolt {
        /// The bolt.
        bolt: Box<crate::combat::ranged::DeflectedBolt>,
    },
    /// A bolt sent back reaches its shooter (ADR-0022 amendment 42).
    ReturnedBolt {
        /// The shooter.
        actor: EntityId,
        /// The attack action (the damage cause).
        action: cotoroid_protocol::ActionId,
        /// What the defender's own protections left of the hit.
        amount: i32,
        /// The weapon's damage type.
        damage_type: i32,
    },
}

/// What a running script can ask about its situation.
#[derive(Debug, Clone)]
pub struct Frame {
    /// The running script's name.
    pub script: Arc<str>,
    /// The object it runs on (`OBJECT_SELF`).
    pub caller: ScriptObject,
    /// Event data of the run.
    pub data: EventData,
    /// What started the run: a delayed script's conversation start is
    /// judged when it runs (ADR-0018 amendment 44).
    pub source: ScriptSource,
    /// The iteration state of this run: `GetFirstObjectInShape`,
    /// `GetFirstObjectInArea` and `GetFirstInPersistentObject` (ADR-0012
    /// amendments 5 and 7). It lives and dies with the run, so a save
    /// (taken between ticks) never holds one.
    pub iterators: Iterators,
}

/// The iterators of one script run (ADR-0012 amendment 5).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Iterators {
    /// `GetFirstObjectInShape` / `GetNextObjectInShape`.
    pub shape: Option<ObjectCursor>,
    /// `GetFirstInPersistentObject` / `GetNextInPersistentObject`.
    pub resident: Option<ObjectCursor>,
    /// `GetFirstObjectInArea` / `GetNextObjectInArea`.
    pub area: Option<ObjectCursor>,
}

/// A list of objects taken when an iteration began, and the position of the
/// next one to hand out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ObjectCursor {
    /// The objects, in iteration order.
    pub list: Vec<EntityId>,
    /// The floor items that follow the entities, in iteration order.
    pub items: Vec<cotoroid_protocol::ItemId>,
    /// Index of the next floor item.
    pub next_item: usize,
    /// Index of the next object `GetNext...` returns.
    pub next: usize,
}

/// Everything the scripts of a world need beyond the entity store.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ScriptState {
    /// Registry, handlers and loaded programs (shared, immutable).
    /// Content: rebuilt from the profile on restore (ADR-0031).
    #[serde(skip, default = "crate::world_save::detached_engine")]
    pub engine: Arc<ScriptEngine>,
    /// Budgets and mode.
    pub config: ScriptConfig,
    /// Due work, ordered by `(due tick, sequence)`.
    pub queue: BTreeMap<(u64, u64), Job>,
    /// The next sequence number.
    pub next_seq: u64,
    /// The module object.
    pub module: ObjState,
    /// The area object.
    pub area: ObjState,
    /// Per-entity script data.
    pub objects: BTreeMap<EntityId, ObjState>,
    /// Entities by lowercase tag, in handle order.
    pub tags: BTreeMap<String, Vec<EntityId>>,
    /// Trigger and encounter polygons (ground projection).
    pub polygons: BTreeMap<EntityId, Vec<Point2>>,
    /// Who is inside each polygon.
    pub occupants: BTreeMap<EntityId, BTreeSet<EntityId>>,
    /// The triggers the main character entered with the leader and has not
    /// walked into itself, with the tick it stops counting as inside
    /// (ADR-0027 amendment 32).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub escorted: BTreeMap<EntityId, u64>,
    /// Globals.
    pub globals: Globals,
    /// `location` values.
    pub locations: Interner<LocationValue>,
    /// `event` values.
    pub events: Interner<EventValue>,
    /// The runs in progress (innermost last).
    /// Empty between steps; not saved (ADR-0031).
    #[serde(skip)]
    pub frames: Vec<Frame>,
    /// Instructions executed by scripts in the current tick.
    pub tick_instructions: u64,
    /// Counters (not part of the determinism hash).
    #[serde(skip)] // ADR-0059: in the debug section
    pub stats: ScriptStats,
    /// Counters of the script animation rules (ADR-0012 amendment 10; not
    /// saved: they restart at zero on a restore, like the other `serde(skip)`
    /// counters of ADR-0031, and are not hashed).
    #[serde(skip)]
    pub animation_counters: AnimationCounters,
    /// Animation lengths per entity model (static, from the MDL and its
    /// supermodels; empty for entities without a model).
    /// Saved as each distinct table once and an index per entity (ADR-0031
    /// amendment 30): many entities share a model.
    #[serde(with = "shared_tables")]
    pub animations: BTreeMap<EntityId, Arc<ModelAnimations>>,
    /// `PrintString` / `AurPostString` output: `(tick, text)`.
    #[serde(skip)] // ADR-0059: in the debug section
    pub log: Vec<(u64, String)>,
    /// What `SendMessageToPC` said and no frontend has taken yet, oldest
    /// first, the newest
    /// [`super::env::PLAYER_MESSAGES`].
    #[serde(skip)]
    pub to_player: std::collections::VecDeque<String>,
    /// The module's conversations (static, shared; ADR-0018).
    /// Content: re-read from the profile on restore (ADR-0031).
    #[serde(skip)]
    pub dialogues: Arc<DialogueLibrary>,
    /// The dialogue state (save-relevant).
    pub dialogue: DialogueState,
    /// Dialogue counters (not hashed).
    #[serde(skip)] // ADR-0059: in the debug section
    pub dialogue_stats: DialogueStats,
    /// Journal quest states by lowercase tag (save-relevant;
    /// `AddJournalQuestEntry`, dialogue quest fields).
    pub journal: BTreeMap<String, i32>,
    /// (KotOR II) What scripts set for the area: the duel
    /// conditions and the transit switch. Left out of a save while default.
    #[serde(default, skip_serializing_if = "super::duel::AreaRules::is_default")]
    pub rules: super::duel::AreaRules,
    /// The objects `CreateObject` can make, by kind and lowercase template
    /// name (static, shared; ADR-0012 amendment 5). Content: built again from
    /// the profile on restore (`module::rebuild`, ADR-0031).
    #[serde(skip)]
    pub spawn_templates: Arc<BTreeMap<(EntityKind, String), SpawnTemplate>>,
    /// The getter calls of the dialogue conditions being run for a reply
    /// pick (ADR-0046 amendment 2). Transient: set and taken within one pick.
    #[serde(skip)]
    pub read_trace: Option<super::read_trace::ReadTrace>,
    /// The zero-delay chain being counted in this tick's script phase
    /// (ADR-0012 amendment 44). Transient: it lives inside one script phase,
    /// and a save is taken between ticks, so a save never holds it.
    #[serde(skip)]
    pub chain: ZeroDelayChain,
}

/// A template `CreateObject` can make (ADR-0012 amendment 5): its parsed
/// blueprint and the script state a new object starts with (tag, flags,
/// locals, conversation and the hooks whose scripts are loaded).
#[derive(Debug, Clone)]
pub struct SpawnTemplate {
    /// The parsed template.
    pub blueprint: cotoroid_formats::blueprint::Blueprint,
    /// The object state a new object starts with.
    pub object: ObjState,
}

/// The zero-delay chain of the script phase being run: how far each job
/// queued for this tick is from the work that started its chain
/// (ADR-0012 amendment 44). Transient; empty outside a script phase.
#[derive(Debug, Clone, Default)]
pub struct ZeroDelayChain {
    /// The tick, and the hops of the job running now.
    pub(crate) running: Option<(u64, u32)>,
    /// The hops of the jobs queued this phase for this tick, by queue key.
    /// A job not here has 0.
    pub(crate) queued: BTreeMap<(u64, u64), u32>,
}

impl Job {
    /// Whether running the job runs a script (a hook, a heartbeat, a
    /// continuation): the jobs the hop limit can put off.
    #[must_use]
    pub fn runs_script(&self) -> bool {
        matches!(
            self,
            Job::Hook { .. } | Job::Heartbeat { .. } | Job::Continuation { .. }
        )
    }
}

impl ScriptState {
    /// Queue `job` at `due` with the next sequence number.
    ///
    /// Work queued for the tick being run, from a run in that tick's script
    /// phase, counts one more zero-delay hop than the run it came from; a
    /// job that would run a script beyond [`MAX_ZERO_DELAY_HOPS`] hops goes
    /// to the next tick instead (ADR-0012 amendment 44).
    ///
    /// [`MAX_ZERO_DELAY_HOPS`]: super::MAX_ZERO_DELAY_HOPS
    pub fn push(&mut self, due: u64, job: Job) {
        let mut due = due;
        let mut hops = None;
        if let Some((now, from)) = self.chain.running
            && due <= now
        {
            let nh = from.saturating_add(1);
            if nh > super::MAX_ZERO_DELAY_HOPS && job.runs_script() {
                due = now.saturating_add(1);
                self.note_put_off(now, &job);
            } else {
                hops = Some(nh);
            }
        }
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        self.queue.insert((due, seq), job);
        if let Some(h) = hops {
            self.chain.queued.insert((due, seq), h);
        }
    }

    /// Starts counting for the job `key` that the script phase of tick `now`
    /// is about to run: its hops are those it was queued with, 0 for work
    /// that was queued before the phase.
    pub(crate) fn chain_enter(&mut self, key: (u64, u64), now: u64) {
        let hops = self.chain.queued.remove(&key).unwrap_or(0);
        self.chain.running = Some((now, hops));
    }

    /// The job has run.
    pub(crate) fn chain_leave(&mut self) {
        self.chain.running = None;
    }

    /// The script phase is over: nothing of the count outlives it.
    pub(crate) fn chain_end(&mut self) {
        self.chain = ZeroDelayChain::default();
    }

    /// Counts a job put off to the next tick by the hop limit, and writes
    /// the first one of each script to the log (once per script; the site
    /// table is the one the nesting and budget refusals use).
    fn note_put_off(&mut self, now: u64, job: &Job) {
        self.stats.zero_delay_put_off = self.stats.zero_delay_put_off.saturating_add(1);
        let name = match job {
            Job::Continuation { continuation, .. } => continuation.script.name.clone(),
            Job::Hook { owner, hook, .. } => self
                .obj(*owner)
                .and_then(|o| o.hooks.get(hook))
                .cloned()
                .unwrap_or_default(),
            Job::Heartbeat { owner } => self
                .obj(*owner)
                .and_then(|o| o.hooks.get(&ScriptHook::Heartbeat))
                .cloned()
                .unwrap_or_default(),
            _ => return,
        };
        let first = self
            .stats
            .abort_sites
            .insert((name.clone(), "zero_delay_hops".to_owned()), None)
            .is_none();
        if first {
            let limit = super::MAX_ZERO_DELAY_HOPS;
            let line = format!(
                "warning: script {name} put off to the next tick: more than {limit} zero-delay hops in one tick"
            );
            if self.log.len() < super::env::LOG_CAPACITY {
                self.log.push((now, line));
            } else {
                self.stats.log_dropped = self.stats.log_dropped.saturating_add(1);
            }
        }
    }

    /// The per-object state of a script object, if it exists.
    #[must_use]
    pub fn obj(&self, object: ScriptObject) -> Option<&ObjState> {
        match object {
            ScriptObject::Module => Some(&self.module),
            ScriptObject::Area => Some(&self.area),
            ScriptObject::Entity(id) => self.objects.get(&id),
        }
    }

    /// Mutable per-object state.
    pub fn obj_mut(&mut self, object: ScriptObject) -> Option<&mut ObjState> {
        match object {
            ScriptObject::Module => Some(&mut self.module),
            ScriptObject::Area => Some(&mut self.area),
            ScriptObject::Entity(id) => self.objects.get_mut(&id),
        }
    }

    /// The innermost running script's name (empty outside a run).
    #[must_use]
    pub fn current_script(&self) -> Arc<str> {
        self.frames
            .last()
            .map_or_else(|| Arc::from(""), |f| f.script.clone())
    }

    /// The innermost run's event data.
    #[must_use]
    pub fn current_data(&self) -> EventData {
        self.frames.last().map(|f| f.data).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interner_shares_handles_and_zero_is_empty() {
        let mut i: Interner<EventValue> = Interner::default();
        let a = i.intern(EventValue::UserDefined(5));
        let b = i.intern(EventValue::UserDefined(6));
        assert_eq!(i.intern(EventValue::UserDefined(5)), a);
        assert_ne!(a, b);
        assert_eq!(a, 1);
        assert_eq!(i.get(0), None);
        assert_eq!(i.get(a), Some(&EventValue::UserDefined(5)));
        assert_eq!(i.get(99), None);
        assert_eq!(i.len(), 2);
    }
}

pub(crate) mod shared_tables {
    //! `ScriptState.animations` as a save writes it (ADR-0031 amendments 30
    //! and 33).
    //!
    //! A save writes every distinct animation table of all its worlds once,
    //! in a pool ahead of the world (`Body.animations`), and each world's
    //! map as the index of each entity's table in that pool. Elsewhere (a
    //! world encoded on its own, or a save written before amendment 33) a
    //! world writes its own tables: `{ tables, entities }`. The reader takes
    //! either: a world with `tables` uses its own, one without uses the pool.
    //! Each distinct table is written once, in the order an entity first names
    //! it; entities of one model share one table in memory too.

    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use cotoroid_protocol::EntityId;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use super::ModelAnimations;
    use crate::world::World;

    /// The pool of the save being written or read on this thread.
    enum Pool {
        /// Writing: the pool and each table's place in it.
        Write(Vec<Arc<ModelAnimations>>),
        /// Reading: the pool as read.
        Read(Vec<Arc<ModelAnimations>>),
    }

    thread_local! {
        static POOL: RefCell<Option<Pool>> = const { RefCell::new(None) };
    }

    /// Clears the pool when dropped, so a failed encode or decode leaves
    /// none behind.
    struct Guard;

    impl Drop for Guard {
        fn drop(&mut self) {
            POOL.with(|p| *p.borrow_mut() = None);
        }
    }

    /// Every distinct table of `world` and the worlds kept in it, in the
    /// order an entity first names it (the world's entities in order, then
    /// each kept world in name order, depth first).
    pub(crate) fn collect(world: &World) -> Vec<Arc<ModelAnimations>> {
        fn walk(world: &World, out: &mut Vec<Arc<ModelAnimations>>) {
            if let Some(script) = world.script.as_deref() {
                for table in script.animations.values() {
                    if !out.iter().any(|t| Arc::ptr_eq(t, table))
                        && !out.iter().any(|t| **t == **table)
                    {
                        out.push(Arc::clone(table));
                    }
                }
            }
            for kept in world.transit.kept.values() {
                walk(kept, out);
            }
        }
        let mut out = Vec::new();
        walk(world, &mut out);
        out
    }

    /// Runs `f` (the save body's encoding) with `pool` as the pool the
    /// worlds' maps index into.
    pub(crate) fn with_write_pool<T>(pool: &[Arc<ModelAnimations>], f: impl FnOnce() -> T) -> T {
        POOL.with(|p| *p.borrow_mut() = Some(Pool::Write(pool.to_vec())));
        let _guard = Guard;
        f()
    }

    /// Runs `f` (the save body's decoding); the body's pool field installs
    /// the pool ([`read_pool`]) before the world is read.
    pub(crate) fn with_read_pool<T>(f: impl FnOnce() -> T) -> T {
        POOL.with(|p| *p.borrow_mut() = None);
        let _guard = Guard;
        f()
    }

    /// The body's pool as written: each table once.
    pub(crate) fn write_pool<S: Serializer>(
        pool: &&[Arc<ModelAnimations>],
        s: S,
    ) -> Result<S::Ok, S::Error> {
        let tables: Vec<&ModelAnimations> = pool.iter().map(|t| &**t).collect();
        tables.serialize(s)
    }

    /// Reads the body's pool and installs it for the world read next.
    ///
    /// # Errors
    ///
    /// The deserializer's.
    pub(crate) fn read_pool<'de, D: Deserializer<'de>>(d: D) -> Result<(), D::Error> {
        let tables: Vec<ModelAnimations> = Vec::deserialize(d)?;
        let tables = tables.into_iter().map(Arc::new).collect();
        POOL.with(|p| *p.borrow_mut() = Some(Pool::Read(tables)));
        Ok(())
    }

    #[derive(Serialize)]
    struct Out<'a> {
        #[serde(skip_serializing_if = "Vec::is_empty")]
        tables: Vec<&'a ModelAnimations>,
        entities: BTreeMap<EntityId, u32>,
    }

    #[derive(Deserialize)]
    struct In {
        #[serde(default)]
        tables: Vec<ModelAnimations>,
        entities: BTreeMap<EntityId, u32>,
    }

    /// The place of `table` in `tables`: the same table first, else an
    /// equal one.
    fn index_in(tables: &[&ModelAnimations], table: &ModelAnimations) -> Option<usize> {
        tables
            .iter()
            .position(|t| std::ptr::eq(*t, table))
            .or_else(|| tables.iter().position(|t| **t == *table))
    }

    pub(super) fn serialize<S: Serializer>(
        map: &BTreeMap<EntityId, Arc<ModelAnimations>>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        let pooled = POOL.with(|p| match &*p.borrow() {
            Some(Pool::Write(pool)) => {
                let refs: Vec<&ModelAnimations> = pool.iter().map(|t| &**t).collect();
                Some(
                    map.iter()
                        .map(|(id, table)| {
                            let i = index_in(&refs, table).ok_or_else(|| {
                                serde::ser::Error::custom(
                                    "an animation table not in the save's pool",
                                )
                            })?;
                            Ok((*id, u32::try_from(i).map_err(serde::ser::Error::custom)?))
                        })
                        .collect::<Result<BTreeMap<_, _>, S::Error>>(),
                )
            }
            _ => None,
        });
        if let Some(entities) = pooled {
            return Out {
                tables: Vec::new(),
                entities: entities?,
            }
            .serialize(s);
        }
        let mut tables: Vec<&ModelAnimations> = Vec::new();
        let mut entities = BTreeMap::new();
        for (id, table) in map {
            let index = match index_in(&tables, table) {
                Some(i) => i,
                None => {
                    tables.push(table);
                    tables.len() - 1
                }
            };
            entities.insert(
                *id,
                u32::try_from(index).map_err(serde::ser::Error::custom)?,
            );
        }
        Out { tables, entities }.serialize(s)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<BTreeMap<EntityId, Arc<ModelAnimations>>, D::Error> {
        let saved = In::deserialize(d)?;
        let resolve = |tables: &[Arc<ModelAnimations>]| {
            saved
                .entities
                .iter()
                .map(|(id, i)| {
                    usize::try_from(*i)
                        .ok()
                        .and_then(|i| tables.get(i))
                        .map(|t| (*id, Arc::clone(t)))
                        .ok_or_else(|| {
                            serde::de::Error::custom("an animation table index out of range")
                        })
                })
                .collect()
        };
        // A world with tables of its own uses them (as does one with no
        // entities); one without uses the save's pool.
        if !saved.tables.is_empty() || saved.entities.is_empty() {
            let own: Vec<Arc<ModelAnimations>> =
                saved.tables.iter().cloned().map(Arc::new).collect();
            return resolve(&own);
        }
        {
            POOL.with(|p| match &*p.borrow() {
                Some(Pool::Read(pool)) => resolve(pool),
                _ => Err(serde::de::Error::custom(
                    "a world's animation tables are in a pool the save does not have",
                )),
            })
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[derive(Serialize, Deserialize)]
        struct Holder {
            #[serde(with = "super")]
            animations: BTreeMap<EntityId, Arc<ModelAnimations>>,
        }

        #[test]
        fn equal_tables_are_saved_once_and_shared_after_a_restore() {
            let a = Arc::new(ModelAnimations::from_lengths([("walk".to_owned(), 1.5)]));
            let a2 = Arc::new(ModelAnimations::from_lengths([("walk".to_owned(), 1.5)]));
            let b = Arc::new(ModelAnimations::from_lengths([("run".to_owned(), 0.5)]));
            let mut animations = BTreeMap::new();
            animations.insert(EntityId::new(3, 0), Arc::clone(&a));
            animations.insert(EntityId::new(1, 0), b);
            animations.insert(EntityId::new(2, 0), a2);
            let bytes =
                cotoroid_save::native::csb::to_vec(&Holder { animations }).expect("encodes");
            let tree = cotoroid_save::native::csb::to_value(&bytes).expect("tree");
            let Some(cotoroid_save::native::CsbValue::Seq(tables)) =
                tree.path(&["animations", "tables"])
            else {
                panic!("tables");
            };
            assert_eq!(tables.len(), 2, "two distinct tables");
            let back: Holder = cotoroid_save::native::csb::from_slice(&bytes).expect("decodes");
            assert_eq!(back.animations.len(), 3);
            let two = &back.animations[&EntityId::new(2, 0)];
            let three = &back.animations[&EntityId::new(3, 0)];
            assert!(Arc::ptr_eq(two, three));
            assert_eq!(**three, *a);
            let again = cotoroid_save::native::csb::to_vec(&back).expect("encodes");
            assert_eq!(again, bytes, "the same bytes again");
        }
    }
}
