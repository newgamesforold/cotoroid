// SPDX-License-Identifier: GPL-3.0-or-later

//! Interaction (ADR-0020, `specs/interaction.md`): the `Interact` command,
//! the approach-and-act action on the actor's queue, door and container
//! open state, and the `Affordances` query.
//!
//! # The rule in one place
//!
//! [`World::validate_interact`] is the eligibility function: `Interact` is
//! validated with it, and every [`Affordance`] carries its error. It runs
//! the actor checks of ADR-0014 decision 3 (exists, party, leader,
//! commandable, context, locks), then the target's default action
//! ([`World::default_action`]). It reads state and never changes it, so
//! the query is pure (ADR-0016 decision 2).
//!
//! # The action (one step per tick at the front of the actor's queue)
//!
//! 1. The target is gone: fail `TargetGone`.
//! 2. A player's interaction while a conversation is in progress: fail
//!    `Cancelled(Conversation)`.
//! 3. The target no longer offers the act: fail `NotAvailable`.
//! 4. The actor is within the act's range (ground distance): stop, face
//!    the target, act ([`InteractionCompleted`](CoreEvent::InteractionCompleted)),
//!    queue the target's hooks due now.
//! 5. Otherwise walk: while the actor's path is this action's, wait; else
//!    plan a path to the approach point ([`approach::approach_point`]) with
//!    cause `Action(id)` (the path follower walks it in phase 3; a talk whose
//!    target stands where no walk leads goes to
//!    [`approach::nearest_reachable_point`] instead). Arriving
//!    at the approach point out of range, or no path, or more than
//!    [`MAX_APPROACH_PLANS`] plans: fail `Unreachable`.
//!
//! Nothing here names a module, tag or resref of the game, reads a clock
//! or iterates a hash container.

pub mod approach;
mod opening;

use std::collections::BTreeMap;

use cotoroid_formats::gff::Struct;
use cotoroid_protocol::{
    ActionId, Affordance, CancelCause, CommandClass, CommandId, CoreEvent, DefaultAction, EntityId,
    EntityKind, InteractEffect, InteractionFailure, PlayContext, Position, QueueMode, RejectReason,
    ScriptHook, ScriptObject, SteerStopReason, Unavailable,
};
use serde::{Deserialize, Serialize};

use crate::angle::facing_from_direction;
use crate::blocking::BlockerKind;
use crate::locomotion::{Locomotion, MoveCause};
use crate::script::{Action, EventData, Job, QueuedAction};
use crate::use_actions::locks::SecurityResult;
use crate::world::{World, from_mm3, movable, to_mm3};

/// **Provisional** range of `Talk`: 4 m of ground distance (reone
/// `kMaxConversationDistance`; KotOR.js uses 4.5 m, xoreos 1 m). Pinned by the interaction
/// tests.
pub const TALK_RANGE_MM: i64 = 4_000;
/// **Provisional** range of opening or closing a door: 2 m (reone
/// `kDefaultMaxObjectDistance` and KotOR.js agree; xoreos 1 m).
pub const DOOR_RANGE_MM: i64 = 2_000;
/// **Provisional** range of using or opening a placeable: 1.5 m (KotOR.js
/// `ActionUseObject`; reone 2 m for containers and none for `OnUsed`,
/// xoreos 1 m).
pub const PLACEABLE_RANGE_MM: i64 = 1_500;
/// Paths an approach may plan before it fails `Unreachable` (a moving
/// target is followed this many times).
pub const MAX_APPROACH_PLANS: u32 = 8;

/// The interaction data of a creature, door or placeable: what content
/// says (read at module load) and the open state (saved).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Interactable {
    /// The object's own conversation (lowercase; GIT instance, else
    /// template).
    pub conversation: Option<String>,
    /// Placeable `Useable`.
    pub useable: bool,
    /// Placeable `HasInventory` (a container).
    pub has_inventory: bool,
    /// Door or placeable `Static`.
    pub is_static: bool,
    /// A door whose `LinkedToModule` names a module (a transition).
    pub transition: bool,
    /// A door with `LinkedTo` and no module (counted, otherwise ignored).
    pub linked_to: bool,
    /// A door whose `LinkedToModule` names a module with `LinkedToFlags` 0:
    /// no transition of its own, its scripts do the leaving (ADR-0023
    /// amendment 1). Using it runs `OnOpen` but the door **stays shut**, as
    /// an exit door does, so a script that offers the way out (a party
    /// screen the player cancels) can be offered again (ADR-0023
    /// amendment 8).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub scripted_exit: bool,
    /// `Locked` at load (used when scripts are off; with scripts the lock
    /// is the script state's flag, `SetLocked`).
    pub locked_at_load: bool,
    /// Open now (doors: `OpenState`, placeables: `Open`, at load).
    pub open: bool,
    /// Who last acted on it (`GetLastUsedBy`, `GetClickingObject`).
    pub last_used_by: Option<EntityId>,
    /// Who last opened it (`GetLastOpenedBy`).
    pub last_opened_by: Option<EntityId>,
    /// Who last closed it (`GetLastClosedBy`).
    pub last_closed_by: Option<EntityId>,
    /// (ADR-0045 amendment 1) The last time an item was put in or taken out
    /// of this container: `GetInventoryDisturbItem` and its siblings read it
    /// in the container's `OnClosed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_disturbed: Option<crate::items::hooks::ItemEvent>,
    /// (ADR-0030) What content says about the lock of a door or placeable.
    #[serde(default)]
    pub lock: Option<crate::use_actions::LockInfo>,
    /// (ADR-0030) Hit points and hardness of a door or placeable (the hit
    /// points are saved state).
    #[serde(default)]
    pub durability: Option<crate::use_actions::Durability>,
    /// (ADR-0030) Who last opened its lock (`GetLastUnlocked`).
    #[serde(default)]
    pub last_unlocked_by: Option<EntityId>,
    /// A placeable's `AnimationState` when it is not the ordinary
    /// one: 1 open, 3 destroyed, 4 activated, 5 deactivated (xoreos and
    /// KotOR.js agree). 0 (default) and 2 (closed) are kept as 0. A value no
    /// table names is kept as it is, so that a frontend can say so. An open
    /// one also starts open. Presentation reads it for the pose the placeable
    /// rests in.
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub animation_state: u8,
    /// (ADR-0024 amendment) A GIT-placed door's or placeable's `Faction`
    /// (instance first, then template). Read only where a script names the
    /// object as a member of its faction (`AdjustReputation`'s source,
    /// [`World::member_faction_of`]); perception and hostility ignore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faction: Option<i32>,
}

/// `AnimationState` of a placeable that starts open.
pub const PLACEABLE_STATE_OPEN: u8 = 1;
/// [`Interactable::animation_state`] of a placeable a script closed
/// (`ANIMATION_PLACEABLE_CLOSE`): it rests in `close` even when its open flag
/// is set. A template's 2 is read as 0, as before.
pub const PLACEABLE_STATE_CLOSED: u8 = 2;
/// [`Interactable::animation_state`] of an activated placeable (rests in `on`).
pub const PLACEABLE_STATE_ACTIVATED: u8 = 4;
/// [`Interactable::animation_state`] of a deactivated placeable (rests in `off`).
pub const PLACEABLE_STATE_DEACTIVATED: u8 = 5;

fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}

fn read_flag(instance: &Struct, template: Option<&Struct>, label: &str) -> Option<bool> {
    instance
        .get_integer(label)
        .or_else(|| template.and_then(|t| t.get_integer(label)))
        .map(|v| v != 0)
}

/// The original game's rule: a placeable's absent `Static` defaults to "not
/// `Useable`". Held (off): many content placeables carry neither
/// field, and the default changes the prepared data every Cotoroid save
/// fingerprints, so it would refuse every existing save. Turn it on at the
/// next change that breaks saves anyway.
pub const STATIC_DEFAULTS_TO_NOT_USEABLE: bool = false;

/// Whether a placeable is static: its `Static` field; while
/// [`STATIC_DEFAULTS_TO_NOT_USEABLE`] is on, an absent one is "not
/// `Useable`". A static placeable is plot (`Plot` is forced).
#[must_use]
pub fn placeable_is_static(template: Option<&Struct>, instance: &Struct) -> bool {
    read_flag(instance, template, "Static").unwrap_or_else(|| {
        STATIC_DEFAULTS_TO_NOT_USEABLE && !read_flag(instance, template, "Useable").unwrap_or(false)
    })
}

fn read_text(s: &Struct, label: &str) -> Option<String> {
    s.get_resref(label)
        .map(|r| r.as_str().to_owned())
        .or_else(|| s.get_string(label).map(str::to_owned))
        .map(|v| v.trim().to_ascii_lowercase())
        .filter(|v| !v.is_empty())
}

/// The interaction data of a GIT object of `kind`, from its instance and
/// template (`None` for kinds that have no default action).
#[must_use]
pub fn read_interactable(
    kind: EntityKind,
    template: Option<&Struct>,
    instance: &Struct,
) -> Option<Interactable> {
    if !matches!(
        kind,
        EntityKind::Creature | EntityKind::Door | EntityKind::Placeable
    ) {
        return None;
    }
    let flag = |label: &str| read_flag(instance, template, label).unwrap_or(false);
    let conversation = read_text(instance, "Conversation")
        .or_else(|| template.and_then(|t| read_text(t, "Conversation")));
    // Transitions are GIT fields; a template value is read too (synthetic
    // tests set it there).
    let module = read_text(instance, "LinkedToModule")
        .or_else(|| template.and_then(|t| read_text(t, "LinkedToModule")));
    let linked =
        read_text(instance, "LinkedTo").or_else(|| template.and_then(|t| read_text(t, "LinkedTo")));
    // `LinkedToFlags` 0 is "not linked" (the NWN convention, ADR-0023
    // amendment 1): the module name alone makes no transition.
    let link_flags = instance
        .get_integer("LinkedToFlags")
        .or_else(|| template.and_then(|t| t.get_integer("LinkedToFlags")))
        .unwrap_or(0);
    Some(Interactable {
        conversation,
        useable: kind == EntityKind::Placeable && flag("Useable"),
        has_inventory: kind == EntityKind::Placeable && flag("HasInventory"),
        is_static: match kind {
            EntityKind::Creature => false,
            EntityKind::Placeable => placeable_is_static(template, instance),
            _ => flag("Static"),
        },
        transition: kind == EntityKind::Door && module.is_some() && link_flags != 0,
        linked_to: kind == EntityKind::Door && module.is_none() && linked.is_some(),
        scripted_exit: kind == EntityKind::Door && module.is_some() && link_flags == 0,
        locked_at_load: kind != EntityKind::Creature && flag("Locked"),
        open: match kind {
            EntityKind::Door => flag("OpenState"),
            EntityKind::Placeable => flag("Open"),
            _ => false,
        },
        lock: crate::use_actions::LockInfo::read(kind, template, instance),
        durability: crate::use_actions::Durability::read(kind, template, instance),
        ..Interactable::default()
    })
}

/// Starts a placeable in its `AnimationState`: the instance's, else
/// the template's; 0 and 2 are the ordinary state and are not kept. An `Open`
/// placeable starts open and ignores its state. A placeable
/// a script creates passes its template as `instance`: the dead Rodian that
/// replaces a creature after a scripted kill starts destroyed, so it lies in
/// its `dead` pose.
pub(crate) fn start_in_placed_state(
    data: &mut Interactable,
    instance: &Struct,
    template: Option<&Struct>,
) {
    data.animation_state = instance
        .get_integer("AnimationState")
        .or_else(|| template.and_then(|t| t.get_integer("AnimationState")))
        .filter(|v| !matches!(v, 0 | 2))
        .and_then(|v| u8::try_from(v).ok())
        .unwrap_or(0);
    if read_flag(instance, template, "Open").unwrap_or(false) {
        data.animation_state = 0;
        data.open = true;
    }
    data.open |= data.animation_state == PLACEABLE_STATE_OPEN;
}

/// [`read_interactable`] for an object placed by the area's GIT: it also
/// starts in its `AnimationState`. Kept apart from the templates that
/// a load rebuilds from content (spawn catalog and kits), whose bytes must
/// match the saves made before this field was read. A placeable a script
/// creates gets its state when it is made instead (`start_in_placed_state`).
#[must_use]
pub fn read_placed_interactable(
    kind: EntityKind,
    template: Option<&Struct>,
    instance: &Struct,
) -> Option<Interactable> {
    let mut data = read_interactable(kind, template, instance)?;
    if kind == EntityKind::Placeable {
        start_in_placed_state(&mut data, instance, template);
    }
    if matches!(kind, EntityKind::Door | EntityKind::Placeable) {
        data.faction = instance
            .get_integer("Faction")
            .or_else(|| template.and_then(|t| t.get_integer("Faction")))
            .and_then(|v| i32::try_from(v).ok());
    }
    Some(data)
}

/// What an interaction action does at the act (ADR-0020).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Act {
    /// The target's default action (the `Interact` command).
    Default,
    /// `ActionOpenDoor`.
    OpenDoor,
    /// `ActionCloseDoor`.
    CloseDoor,
    /// `ActionInteractObject`: the placeable's action, whatever its
    /// `Useable` flag.
    UsePlaceable,
    /// (ADR-0030) The `Security` command or `ActionUnlockObject`: a skill
    /// check against the lock, then the default act when it opens.
    Security,
}

/// Who queued an interaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InteractSource {
    /// The player's `Interact` command.
    Player(CommandId),
    /// A script routine.
    Script,
}

/// An approach-and-act action on an actor's queue (saved with the queue).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InteractAction {
    /// The object acted on.
    pub target: EntityId,
    /// What to do there.
    pub act: Act,
    /// Who queued it.
    pub source: InteractSource,
    /// The tick of its first step (the approach length counts from it).
    pub first_step: Option<u64>,
    /// The approach point of the path last planned.
    pub approach: Option<Position>,
    /// Paths planned so far.
    pub plans: u32,
    /// The tick the opening stage of a placeable use ends (ADR-0020
    /// amendment 8); `None` before and after it. Not saved: a restored
    /// action finds the placeable open and goes on to the use.
    #[serde(skip)]
    pub opening_until: Option<u64>,
}

/// A validated `Interact` command (phase 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InteractPlan {
    pub(crate) actor: EntityId,
    pub(crate) target: EntityId,
    pub(crate) queue: QueueMode,
    /// Given when the result is emitted.
    pub(crate) action: ActionId,
}

/// Interaction counters (tooling; not hashed).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct InteractStats {
    /// Interactions queued (commands and routines).
    pub queued: u64,
    /// Acts, by effect.
    pub acts: BTreeMap<String, u64>,
    /// Failures, by reason.
    pub failures: BTreeMap<String, u64>,
    /// Paths planned by approaches.
    pub plans: u64,
    /// Hooks queued by acts, by hook.
    pub hooks: BTreeMap<String, u64>,
    /// Containers opened (there is no inventory yet).
    pub containers_opened: u64,
    /// `GetIsDoorActionPossible` calls with an action the core does not
    /// model (unlock by skill, bash, ignore, knock), answered `FALSE`.
    pub door_actions_unmodelled: u64,
    /// (ADR-0024 amendment 14) Doors and placeables a script moved to a
    /// faction (`ChangeToStandardFaction`).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub object_faction_changes: u64,
    /// Placeables loaded with an `AnimationState` other than 0 and 2,
    /// by value (1, 3, 4 and 5 have a pose; any other value has none and is
    /// shown as an ordinary placeable).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub placeable_states: BTreeMap<u8, u64>,
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

fn bump(map: &mut BTreeMap<String, u64>, key: &str) {
    *map.entry(key.to_owned()).or_insert(0) += 1;
}

/// A stable name of an unavailability reason.
#[must_use]
pub fn unavailable_name(u: Unavailable) -> &'static str {
    match u {
        Unavailable::NoAction => "no_action",
        Unavailable::SelfTarget => "self_target",
        Unavailable::NoDialogue => "no_dialogue",
        Unavailable::NotUseable => "not_useable",
        Unavailable::AlreadyOpen => "already_open",
        Unavailable::TransitionNotBuilt => "transition_not_built",
        Unavailable::Hostile => "hostile",
        Unavailable::Dead => "dead",
        Unavailable::NotLocked => "not_locked",
        Unavailable::Held => "held",
        Unavailable::Fighting => "fighting",
        _ => "other",
    }
}

/// A stable name of a default action.
#[must_use]
pub fn action_name(a: DefaultAction) -> &'static str {
    match a {
        DefaultAction::Talk => "talk",
        DefaultAction::Open => "open",
        DefaultAction::OpenContainer => "open_container",
        DefaultAction::Use => "use",
        DefaultAction::Close => "close",
        DefaultAction::Attack => "attack",
        DefaultAction::Transition => "transition",
        DefaultAction::Security => "security",
        _ => "other",
    }
}

/// A stable name of an act's effect.
#[must_use]
pub fn effect_name(e: InteractEffect) -> &'static str {
    match e {
        InteractEffect::ConversationRequested => "conversation_requested",
        InteractEffect::DoorOpened => "door_opened",
        InteractEffect::DoorClosed => "door_closed",
        InteractEffect::Locked => "locked",
        InteractEffect::ContainerOpened => "container_opened",
        InteractEffect::ContainerAlreadyOpen => "container_already_open",
        InteractEffect::Used => "used",
        InteractEffect::Nothing => "nothing",
        InteractEffect::TransitionRequested => "transition_requested",
        InteractEffect::Unlocked => "unlocked",
        InteractEffect::PickFailed => "pick_failed",
        _ => "other",
    }
}

/// A stable name of a failure.
#[must_use]
pub fn failure_name(f: InteractionFailure) -> String {
    match f {
        InteractionFailure::TargetGone => "target_gone".into(),
        InteractionFailure::Unreachable => "unreachable".into(),
        InteractionFailure::NotAvailable(u) => format!("not_available:{}", unavailable_name(u)),
        InteractionFailure::Cancelled(c) => format!(
            "cancelled:{}",
            match c {
                CancelCause::Steer => "steer",
                CancelCause::MoveIntent => "move_intent",
                CancelCause::ClearAllActions => "clear_all_actions",
                CancelCause::Replaced => "replaced",
                CancelCause::Conversation => "conversation",
                CancelCause::Death => "death",
                _ => "other",
            }
        ),
        _ => "other".into(),
    }
}

/// A stable name of a hook (counters, CLI).
#[must_use]
pub fn hook_name(h: ScriptHook) -> &'static str {
    match h {
        ScriptHook::Open => "open",
        ScriptHook::Closed => "closed",
        ScriptHook::FailToOpen => "fail_to_open",
        ScriptHook::Used => "used",
        ScriptHook::Unlock => "unlock",
        _ => "other",
    }
}

/// The range of an act (ground distance, millimetres). An attack's reach
/// is the attacker's weapon's (`World::weapon_profile`); this gives the
/// melee reach for it.
#[must_use]
pub const fn range_of(action: DefaultAction) -> i64 {
    match action {
        DefaultAction::Talk => TALK_RANGE_MM,
        DefaultAction::Open | DefaultAction::Close | DefaultAction::Transition => DOOR_RANGE_MM,
        DefaultAction::Attack => crate::combat::MELEE_RANGE_MM,
        _ => PLACEABLE_RANGE_MM,
    }
}

impl World {
    /// The range of `act` for `actor` (ADR-0015 amendment 34): [`range_of`],
    /// except that where `GameTraits::use_range_follows_body` holds the
    /// range of using a placeable is the actor's personal space plus
    /// 0.75 m.
    #[must_use]
    pub fn act_range_mm(&self, actor: EntityId, act: DefaultAction) -> i64 {
        let fixed = range_of(act);
        if fixed == PLACEABLE_RANGE_MM && act != DefaultAction::Attack {
            return self.placeable_range_mm(actor);
        }
        fixed
    }

    /// The range of using a placeable for `actor`.
    #[must_use]
    pub fn placeable_range_mm(&self, actor: EntityId) -> i64 {
        if !self.game.traits().use_range_follows_body {
            return PLACEABLE_RANGE_MM;
        }
        self.body_radius_mm(actor)
            .map_or(PLACEABLE_RANGE_MM, |r| r + USE_MARGIN_MM)
    }
}

/// What a body adds to its personal space to reach a placeable where
/// `GameTraits::use_range_follows_body` holds (mm).
const USE_MARGIN_MM: i64 = 750;

/// One step of an approach (ADR-0020 section 4), shared by interactions
/// and attacks (ADR-0022).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ApproachStep {
    /// The actor walks this action's path.
    Walking,
    /// A path to the approach point was planned.
    Planned,
    /// No way into range.
    Unreachable,
}

/// What a walk is for, where that says whether placeables shut the walker in
/// (ADR-0015 amendment 38) and which found mines it goes round (ADR-0056).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Errand {
    /// What it leads to, which itself shuts nobody in (`None` for a place on
    /// the ground).
    pub(crate) target: Option<EntityId>,
    /// The range of an act that reaches through bars, millimetres.
    pub(crate) reach: Option<i64>,
    /// The player ordered it ([`crate::ai::safety::ordered_walk`]): the walk
    /// keeps out of found mines.
    pub(crate) is_ordered: bool,
}

/// Where an approach goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ApproachGoal {
    /// What the act is done to (`None` for a place on the ground).
    pub(crate) target: Option<EntityId>,
    /// The target's position.
    pub(crate) there: Position,
    /// The act's range (ground distance, millimetres).
    pub(crate) range: i64,
    /// The steer-stop reason when the approach takes over a steer.
    pub(crate) stop: SteerStopReason,
    /// Whether a walk under way turns after a target that has moved away from
    /// where it leads (an attack or a power; a talk or a door waits for the
    /// path's end).
    pub(crate) chase: bool,
    /// Whether, when the target stands on walkable ground the actor cannot
    /// walk to (a shopkeeper behind a counter, on a separate island of the
    /// mesh), the approach goes to the reachable point nearest to it instead:
    /// every interaction (a talk; a use, the crystal formations of a
    /// cave that stand on their own islands of the mesh), not an
    /// attack, a power or a skill.
    pub(crate) reach_across: bool,
}

fn ground_sq(a: Position, b: Position) -> i128 {
    let dx = i128::from(a.x_mm) - i128::from(b.x_mm);
    let dy = i128::from(a.y_mm) - i128::from(b.y_mm);
    dx * dx + dy * dy
}

pub(crate) fn within(a: Position, b: Position, range: i64) -> bool {
    let r = i128::from(range.max(0));
    ground_sq(a, b) <= r * r
}

/// The ground distance rounded to the nearest millimetre.
fn ground_mm(a: Position, b: Position) -> u64 {
    let sq = ground_sq(a, b);
    let r = sq.isqrt();
    let mm = if sq - r * r > r { r + 1 } else { r };
    u64::try_from(mm).unwrap_or(u64::MAX)
}

impl World {
    /// Installs the interaction data of an entity (module loading).
    pub(crate) fn set_interactable(&mut self, id: EntityId, data: Option<Interactable>) {
        if let Some(state) = data.as_ref().map(|d| d.animation_state).filter(|s| *s != 0) {
            *self
                .interact_stats
                .placeable_states
                .entry(state)
                .or_insert(0) += 1;
        }
        if let Some(e) = self.entities.get_mut(&id) {
            e.interact = data.map(Box::new);
        }
    }

    /// The interaction data of an entity (doors, placeables, creatures).
    #[must_use]
    pub fn interactable(&self, id: EntityId) -> Option<&Interactable> {
        self.entities.get(&id).and_then(|e| e.interact.as_deref())
    }

    /// A placeable's `AnimationState` when it is not the ordinary one (see
    /// [`Interactable::animation_state`]); 0 for anything else.
    #[must_use]
    pub fn placeable_animation_state(&self, id: EntityId) -> u8 {
        self.interactable(id).map_or(0, |i| i.animation_state)
    }

    /// Whether the model of `id` (its supermodels included) has the clip
    /// `name`, as the script animation timing read it at load. False when
    /// scripts are off or the model was not read. Presentation reads it to
    /// choose a resting clip the model really has.
    #[must_use]
    pub fn entity_has_clip(&self, id: EntityId, name: &str) -> bool {
        self.script
            .as_deref()
            .and_then(|s| s.animations.get(&id))
            .is_some_and(|m| m.contains(name))
    }

    /// Interaction counters (not hashed).
    #[must_use]
    pub fn interact_stats(&self) -> &InteractStats {
        &self.interact_stats
    }

    /// The lock flag of a door or placeable: the script state's (`SetLocked`)
    /// when scripts run, else the content's.
    #[must_use]
    pub fn is_locked(&self, id: EntityId) -> bool {
        match self.script.as_deref().and_then(|s| s.objects.get(&id)) {
            Some(o) => o.locked,
            None => self.interactable(id).is_some_and(|i| i.locked_at_load),
        }
    }

    fn has_dialogue_hook(&self, id: EntityId) -> bool {
        self.has_script_hook(id, ScriptHook::Dialogue)
    }

    /// Whether `id` has a loaded script for `hook`.
    fn has_script_hook(&self, id: EntityId, hook: ScriptHook) -> bool {
        self.script
            .as_deref()
            .and_then(|s| s.objects.get(&id))
            .is_some_and(|o| o.hooks.contains_key(&hook))
    }

    /// Whether `target` is in the fight (ADR-0020 amendment 4): it is in
    /// combat itself ([`World::in_combat`], `GetIsInCombat`), or it perceives
    /// (sees or hears, as its `OnPerception` does) a living creature it holds
    /// hostile that is in combat. The second covers
    /// a friendly that a fight has just reached: its own AI joins on its next
    /// perception or heartbeat, seconds later, and until then it has no
    /// round of its own. A creature that perceives no enemy fighting (one
    /// standing by out of range, or neutral to the foes) is not in the fight.
    #[must_use]
    pub fn in_the_fight(&self, target: EntityId) -> bool {
        if self.in_combat(target) {
            return true;
        }
        self.perceiver(target).is_some_and(|p| {
            p.seen.iter().chain(&p.heard).any(|&other| {
                self.in_combat(other)
                    && crate::faction::hostility(self, target, other)
                        == crate::faction::Hostility::Hostile
            })
        })
    }

    /// The default action `target` offers `actor`, from the target alone
    /// (ADR-0020 decision 3): a creature with a conversation or a dialogue
    /// hook talks; a closed door opens (a locked one fails to open at the
    /// act); a useable placeable opens as a container, else talks when it
    /// has a conversation and no `OnUsed` script, else is used.
    ///
    /// # Errors
    ///
    /// `UnknownTarget`, or `CannotInteract` with the reason.
    pub fn default_action(
        &self,
        actor: EntityId,
        target: EntityId,
    ) -> Result<DefaultAction, RejectReason> {
        let t = self
            .entities
            .get(&target)
            .ok_or(RejectReason::UnknownTarget)?;
        let no = |u| Err(RejectReason::CannotInteract(u));
        if target == actor {
            return no(Unavailable::SelfTarget);
        }
        let data = t.interact.as_deref();
        match t.kind {
            // A body that still holds things is a container (ADR-0025
            // amendment 2); an empty one is not interactable.
            EntityKind::Creature if self.is_dead(target) => {
                if self.has_remains(target) {
                    Ok(DefaultAction::OpenContainer)
                } else {
                    no(Unavailable::Dead)
                }
            }
            EntityKind::Creature if self.attack_default(actor, target).is_some() => {
                Ok(DefaultAction::Attack)
            }
            EntityKind::Creature => {
                let talks = data.is_some_and(|i| i.conversation.is_some())
                    || self.has_dialogue_hook(target);
                // A creature a state effect holds (paralysis, stun, sleep,
                // horror and their cut-scene kinds, choke, push, whirlwind)
                // offers no conversation: the frozen companions of a
                // cut-scene stasis are not there to chat (provisional).
                // Scripts still start conversations with held creatures.
                if talks && self.is_debilitated(target) {
                    no(Unavailable::Held)
                } else if talks && self.in_the_fight(target) {
                    // A creature in the fight is not talked to (ADR-0020
                    // amendment 4): a friendly beside the
                    // party would otherwise open its conversation mid-fight,
                    // such as a victory talk its script starts when the foe
                    // dies. Scripts still start conversations with it.
                    no(Unavailable::Fighting)
                } else if talks {
                    Ok(DefaultAction::Talk)
                } else {
                    no(Unavailable::NoDialogue)
                }
            }
            EntityKind::Door => {
                let Some(i) = data else {
                    return no(Unavailable::NoAction);
                };
                if i.transition {
                    // A door that leads to another module: a transition when
                    // the world can load one (ADR-0023), else refused. A
                    // `Static` one too: content unlocks such a door to let
                    // the player leave (ADR-0020 amendment 7).
                    if self.has_module_source() {
                        Ok(DefaultAction::Transition)
                    } else {
                        no(Unavailable::TransitionNotBuilt)
                    }
                } else if i.is_static {
                    no(Unavailable::NotUseable)
                } else if i.open {
                    no(Unavailable::AlreadyOpen)
                } else {
                    Ok(DefaultAction::Open)
                }
            }
            EntityKind::Placeable => {
                let Some(i) = data else {
                    return no(Unavailable::NoAction);
                };
                // A placeable destroyed by damage with nothing to take from
                // offers nothing more: its `OnUsed` no longer runs
                // and the frontend neither highlights nor picks it. A
                // destroyed container stays open to be emptied.
                let wrecked = i.durability.as_ref().is_some_and(|d| d.destroyed);
                if i.is_static || !i.useable || (wrecked && !i.has_inventory) {
                    no(Unavailable::NotUseable)
                } else {
                    Ok(self.placeable_action(target, i))
                }
            }
            _ => no(Unavailable::NoAction),
        }
    }

    /// The eligibility function of ADR-0020 (see the module docs): what
    /// `Interact { actor, target }` would act with, or why it is refused.
    ///
    /// # Errors
    ///
    /// The command's reject reason.
    pub fn validate_interact(
        &self,
        actor: EntityId,
        target: EntityId,
    ) -> Result<DefaultAction, RejectReason> {
        self.check_actor(actor, true, Some(CommandClass::Interaction), true)?;
        if !self.entities.get(&actor).is_some_and(|e| movable(e.kind)) {
            return Err(RejectReason::NotMovable);
        }
        // Without scripts there are no action queues to put it on.
        if self.script.is_none() {
            return Err(RejectReason::UnsupportedCommand);
        }
        match self.default_action(actor, target)? {
            // A hostile is attacked with `Attack`, not `Interact` (ADR-0022).
            DefaultAction::Attack => Err(RejectReason::CannotInteract(Unavailable::Hostile)),
            act => Ok(act),
        }
    }

    /// `Query::Affordances { actor }`: every creature, door and placeable
    /// other than the actor, with its default action and the result
    /// `Interact` would get, by ground distance then id. Pure.
    #[must_use]
    pub fn affordances(&self, actor: EntityId) -> Vec<Affordance> {
        let Some(origin) = self.entities.get(&actor).map(|e| e.position) else {
            return Vec::new();
        };
        let mut out: Vec<Affordance> = self
            .entities
            .iter()
            .filter(|(id, e)| {
                **id != actor
                    && matches!(
                        e.kind,
                        EntityKind::Creature | EntityKind::Door | EntityKind::Placeable
                    )
            })
            .map(|(id, e)| {
                let action = self.default_action(actor, *id).ok();
                let situated = matches!(e.kind, EntityKind::Door | EntityKind::Placeable);
                // An attack is validated and reached as the `Attack`
                // command is (ADR-0022); everything else as `Interact`.
                let (reach, unavailable) = if action == Some(DefaultAction::Attack) {
                    (
                        self.attack_range_mm(actor, *id, &self.weapon_profile(actor)),
                        self.validate_attack(actor, *id).err(),
                    )
                } else {
                    (
                        action.map_or(0, |a| self.act_range_mm(actor, a)),
                        self.validate_interact(actor, *id).err(),
                    )
                };
                Affordance {
                    target: *id,
                    kind: e.kind,
                    action,
                    distance_mm: ground_mm(origin, e.position),
                    in_range: action.is_some() && self.in_reach_of(actor, *id, reach),
                    line_of_sight: self.line_of_sight(actor, *id),
                    hostile: (e.kind == EntityKind::Creature).then(|| {
                        crate::faction::hostility(self, actor, *id)
                            == crate::faction::Hostility::Hostile
                    }),
                    open: situated.then(|| e.interact.as_deref().is_some_and(|i| i.open)),
                    locked: situated.then(|| self.is_locked(*id)),
                    unavailable,
                    extra: self.extra_actions(actor, *id),
                }
            })
            .collect();
        out.sort_by_key(|a| (a.distance_mm, a.target));
        out
    }

    /// Phase 1: an accepted `Interact`. `Replace` cancels the actor's
    /// pending interactions, clears its queue and stops its locomotion
    /// first.
    pub(crate) fn apply_interact(&mut self, command: CommandId, plan: InteractPlan) {
        let actor = plan.actor;
        if plan.queue == QueueMode::Replace {
            // A committed round of an attack is kept to its end (ADR-0022).
            self.clear_for_player(actor, CancelCause::Replaced, SteerStopReason::Interaction);
            self.drop_orders(actor, cotoroid_protocol::OrderDropReason::Replaced);
        }
        let action = Action::Interact(InteractAction {
            target: plan.target,
            act: Act::Default,
            source: InteractSource::Player(command),
            first_step: None,
            approach: None,
            plans: 0,
            opening_until: None,
        });
        if let Some(o) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.objects.get_mut(&actor))
        {
            o.actions.push_back(QueuedAction {
                id: plan.action,
                action,
                started: false,
                user: false,
            });
            self.interact_stats.queued += 1;
        }
    }

    /// Reports every interaction on `actor`'s queue as cancelled by
    /// `cause` (called just before the queue is cleared or a steer removes
    /// them; interactions are not committed, ADR-0015 decision 3).
    pub(crate) fn cancel_interactions(&mut self, actor: EntityId, cause: CancelCause) {
        let pending: Vec<(ActionId, EntityId, bool)> = self
            .script
            .as_deref()
            .and_then(|s| s.objects.get(&actor))
            .map(|o| {
                o.actions
                    .iter()
                    .filter_map(|q| match &q.action {
                        Action::Interact(a) => Some((q.id, a.target, a.opening_until.is_some())),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        for (action, target, opening) in pending {
            if opening {
                self.cancel_opening_stage(actor, target);
            }
            self.report_failure(action, actor, target, InteractionFailure::Cancelled(cause));
        }
    }

    fn report_failure(
        &mut self,
        action: ActionId,
        actor: EntityId,
        target: EntityId,
        reason: InteractionFailure,
    ) {
        let tick = self.tick();
        bump(&mut self.interact_stats.failures, &failure_name(reason));
        self.out.push(CoreEvent::InteractionFailed {
            tick,
            action,
            actor,
            target,
            reason,
        });
    }

    /// Queues an interaction from a script routine on `owner` (refused,
    /// counted, when it is not commandable).
    pub(crate) fn queue_script_interaction(
        &mut self,
        owner: ScriptObject,
        target: EntityId,
        act: Act,
    ) {
        let ScriptObject::Entity(id) = owner else {
            return;
        };
        let Some(s) = self.script.as_deref_mut() else {
            return;
        };
        match s.objects.get(&id).map(|o| o.commandable) {
            None => return,
            Some(false) => {
                s.stats.refused_uncommandable += 1;
                return;
            }
            Some(true) => {}
        }
        let action_id = self.next_action_id();
        if let Some(o) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.objects.get_mut(&id))
        {
            o.actions.push_back(QueuedAction {
                id: action_id,
                action: Action::Interact(InteractAction {
                    target,
                    act,
                    source: InteractSource::Script,
                    first_step: None,
                    approach: None,
                    plans: 0,
                    opening_until: None,
                }),
                started: false,
                user: false,
            });
            self.interact_stats.queued += 1;
        }
    }

    /// The act an interaction would do now, or why it cannot.
    fn resolve_act(
        &self,
        actor: EntityId,
        a: &InteractAction,
    ) -> Result<DefaultAction, Unavailable> {
        let unavailable = |r: RejectReason| match r {
            RejectReason::CannotInteract(u) => u,
            _ => Unavailable::NoAction,
        };
        let kind = self.entities.get(&a.target).map(|e| e.kind);
        let data = self.interactable(a.target);
        match a.act {
            Act::Default => match self.default_action(actor, a.target).map_err(unavailable)? {
                // The target turned hostile: it is attacked, not used.
                DefaultAction::Attack => Err(Unavailable::Hostile),
                act => Ok(act),
            },
            Act::OpenDoor => match (kind, data) {
                (Some(EntityKind::Door), Some(i)) if i.open => Err(Unavailable::AlreadyOpen),
                (Some(EntityKind::Door), Some(_)) => Ok(DefaultAction::Open),
                _ => Err(Unavailable::NoAction),
            },
            Act::CloseDoor => match (kind, data) {
                // A destroyed door cannot be closed (ADR-0030 am. 28).
                (Some(EntityKind::Door), Some(_)) if self.is_destroyed_door(a.target) => {
                    Err(Unavailable::NotUseable)
                }
                (Some(EntityKind::Door), Some(_)) => Ok(DefaultAction::Close),
                _ => Err(Unavailable::NoAction),
            },
            Act::UsePlaceable => match (kind, data) {
                (Some(EntityKind::Placeable), Some(i)) => Ok(self.placeable_action(a.target, i)),
                _ => Err(Unavailable::NoAction),
            },
            Act::Security => match (kind, data) {
                // A door already open has nothing to pick, and no failure
                // to report through its `OnFailToOpen`.
                (Some(EntityKind::Door), Some(i)) if i.open => Err(Unavailable::AlreadyOpen),
                (Some(EntityKind::Door | EntityKind::Placeable), Some(i))
                    if !i.is_static && self.is_locked(a.target) =>
                {
                    Ok(DefaultAction::Security)
                }
                (Some(EntityKind::Door | EntityKind::Placeable), Some(_)) => {
                    Err(Unavailable::NotLocked)
                }
                _ => Err(Unavailable::NoAction),
            },
        }
    }

    fn pop_front_if(&mut self, actor: EntityId, id: ActionId) {
        if let Some(o) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.objects.get_mut(&actor))
            && o.actions.front().is_some_and(|q| q.id == id)
        {
            o.actions.pop_front();
        }
    }

    fn store_front(&mut self, actor: EntityId, id: ActionId, a: InteractAction) {
        if let Some(q) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.objects.get_mut(&actor))
            .and_then(|o| o.actions.front_mut())
            && q.id == id
        {
            q.action = Action::Interact(a);
        }
    }

    /// Stops the actor's path if it is this action's (no event: the
    /// action's own outcome reports it).
    fn stop_own_path(&mut self, actor: EntityId, id: ActionId) {
        if let Some(e) = self.entities.get_mut(&actor)
            && e.locomotion.cause() == Some(MoveCause::Action(id))
        {
            e.locomotion = Locomotion::Idle;
        }
    }

    fn fail(
        &mut self,
        actor: EntityId,
        id: ActionId,
        target: EntityId,
        reason: InteractionFailure,
    ) {
        self.stop_own_path(actor, id);
        self.pop_front_if(actor, id);
        self.report_failure(id, actor, target, reason);
    }

    /// Phase 2: one step of the interaction at the front of `owner`'s queue
    /// (see the module docs).
    pub(crate) fn step_interact(
        &mut self,
        owner: ScriptObject,
        id: ActionId,
        mut a: InteractAction,
    ) {
        let ScriptObject::Entity(actor) = owner else {
            // The module and the area cannot act on objects.
            if let Some(o) = self.script.as_deref_mut().and_then(|s| s.obj_mut(owner)) {
                o.actions.pop_front();
            }
            return;
        };
        let now = self.now();
        let first = *a.first_step.get_or_insert(now);
        let target = a.target;
        if !self.entities.contains_key(&target) {
            self.fail(actor, id, target, InteractionFailure::TargetGone);
            return;
        }
        if matches!(a.source, InteractSource::Player(_))
            && matches!(self.control.context(), PlayContext::Conversation { .. })
        {
            self.fail(
                actor,
                id,
                target,
                InteractionFailure::Cancelled(CancelCause::Conversation),
            );
            return;
        }
        let act = match self.resolve_act(actor, &a) {
            Ok(act) => act,
            Err(u) => {
                self.fail(actor, id, target, InteractionFailure::NotAvailable(u));
                return;
            }
        };
        let (Some(here), Some(there)) = (
            self.entities.get(&actor).map(|e| e.position),
            self.entities.get(&target).map(|e| e.position),
        ) else {
            return;
        };
        // A Security attempt reaches a door as far as opening it does
        // (ADR-0030); every other act has its own range.
        let reach = if act == DefaultAction::Security
            && self
                .entities
                .get(&target)
                .is_some_and(|e| e.kind == EntityKind::Door)
        {
            DOOR_RANGE_MM
        } else {
            self.act_range_mm(actor, act)
        };
        // An object that cannot walk (a trigger, a placeable, another door)
        // opens or closes a door from where it is: a floor trigger whose
        // script opens a vault door across the room.
        let opens_from_afar = matches!(act, DefaultAction::Open | DefaultAction::Close)
            && self.entities.get(&actor).is_some_and(|e| !movable(e.kind));
        let by_player = matches!(a.source, InteractSource::Player(_));
        // The player's hand and voice do not reach across a shut door: the
        // actor walks on, round it or through it (amendment 5).
        let by_voice = act == DefaultAction::Talk
            && self
                .entities
                .get(&target)
                .is_some_and(|e| e.kind == EntityKind::Creature);
        let across = by_player
            && self
                .shut_door_between(here, there, target, by_voice)
                .is_some();
        if actor == target || opens_from_afar || (self.in_reach_of(actor, target, reach) && !across)
        {
            let staged = match self.opening_stage(actor, target, act, &mut a) {
                opening::OpeningStage::Hold => {
                    self.stop_own_path(actor, id);
                    self.store_front(actor, id, a);
                    return;
                }
                opening::OpeningStage::Proceed(staged) => staged,
            };
            self.act(
                actor,
                id,
                target,
                act,
                now.saturating_sub(first),
                by_player,
                staged,
            );
            return;
        }
        let goal = ApproachGoal {
            target: Some(target),
            there,
            range: reach,
            stop: SteerStopReason::Interaction,
            chase: false,
            reach_across: true,
        };
        match self.approach_step(actor, id, goal, &mut a.approach, &mut a.plans) {
            ApproachStep::Walking => self.store_front(actor, id, a),
            ApproachStep::Planned => {
                self.interact_stats.plans += 1;
                self.store_front(actor, id, a);
            }
            ApproachStep::Unreachable => {
                self.fail(actor, id, target, InteractionFailure::Unreachable);
            }
        }
    }

    /// Whether the closed `door` opens when a mover walks into it (a plain
    /// door that is not locked). A closed door that does not stays shut.
    pub(crate) fn opens_when_walked_into(&self, door: EntityId) -> bool {
        let plain = self.entities.get(&door).is_some_and(|e| {
            e.kind == EntityKind::Door
                && e.interact
                    .as_deref()
                    .is_some_and(|i| !i.open && !i.is_static && !i.transition && !i.linked_to)
        });
        plain && !self.is_locked(door)
    }

    /// Whether a planned walk of `actor` from `here` along `corners` runs into
    /// a closed door that stays shut (locked, or one that walking does not
    /// open) other than the door standing at `there`, the target itself. The
    /// walkmesh does not know doors, so the path goes straight through one;
    /// the walker would slide along it until it gave up.
    fn path_meets_shut_door(
        &self,
        actor: EntityId,
        here: Position,
        corners: &[Position],
        there: Position,
    ) -> bool {
        let mut from = here;
        for &to in corners {
            if let Some((door, BlockerKind::Door)) = self.step_blocked_by(actor, from, to)
                && !self.opens_when_walked_into(door)
                && self
                    .entities
                    .get(&door)
                    .is_some_and(|e| e.position != there)
            {
                return true;
            }
            from = to;
        }
        false
    }

    /// One step of an approach to `goal` for action `id` of `actor`
    /// (ADR-0020 section 4): while the actor walks this action's path,
    /// `Walking`; else plan a path to the approach point (cause
    /// `Action(id)`; a steer of the actor ends with `goal.stop`), or
    /// `Unreachable` when no approach point exists, it is itself out of
    /// range, the actor already stands on it or arrived there without
    /// coming into range, [`MAX_APPROACH_PLANS`] paths were planned, or no
    /// path exists.
    pub(crate) fn approach_step(
        &mut self,
        actor: EntityId,
        id: ActionId,
        goal: ApproachGoal,
        approach: &mut Option<Position>,
        plans: &mut u32,
    ) -> ApproachStep {
        let Some(entity) = self.entities.get(&actor) else {
            return ApproachStep::Unreachable;
        };
        if !movable(entity.kind) {
            return ApproachStep::Unreachable;
        }
        if entity.locomotion.cause() == Some(MoveCause::Action(id)) {
            if goal.chase {
                self.chase_target(actor, id, &goal, approach);
            }
            return ApproachStep::Walking;
        }
        let here = entity.position;
        let there = goal.there;
        let arrived = entity.arrived == Some(MoveCause::Action(id));
        // A path to the same point that blockers held for too long (ADR-0015
        // amendment 4) is as good as one that ended short: no use planning
        // it again.
        let gave_up = entity.gave_up == Some(MoveCause::Action(id));
        let bumped_out = gave_up && entity.progress.bumped_out();
        let point = match self.walkmesh() {
            Some(mesh) => approach::approach_point(mesh, to_mm3(there)).map(from_mm3),
            None => Some(there),
        };
        let Some(point) = point else {
            return ApproachStep::Unreachable;
        };
        // A target on walkable ground the actor cannot walk to: go to the
        // reachable point nearest to it (a talk across a counter).
        // Bars do not keep a hand or a voice in (ADR-0015 amendment 38).
        let errand = Some(Errand {
            target: goal.target,
            reach: goal.reach_across.then_some(goal.range),
            is_ordered: crate::ai::safety::ordered_walk(self, actor, id),
        });
        let point = if goal.reach_across && self.plan_move_for(actor, point, errand).is_err() {
            self.walkmesh()
                .and_then(|mesh| {
                    approach::nearest_reachable_point(mesh, to_mm3(here), to_mm3(there))
                })
                .map_or(point, from_mm3)
        } else {
            point
        };
        let standing_there = here.x_mm == point.x_mm && here.y_mm == point.y_mm;
        // A fighter held by the creatures between it and its target approaches
        // once more, from where they all stand now (ADR-0015 amendments 31 and
        // 32).
        if bumped_out
            && goal.chase
            && *approach == Some(point)
            && *plans < MAX_APPROACH_PLANS
            && let Ok(planned) = self.plan_move_party_for(actor, point, errand)
            && !self.path_meets_shut_door(actor, here, &planned.corners, there)
        {
            *plans = MAX_APPROACH_PLANS;
            if let Some(e) = self.entities.get_mut(&actor) {
                e.progress = crate::blocking::Progress::default();
            }
            self.begin_move(actor, planned, MoveCause::Action(id), goal.stop);
            return ApproachStep::Planned;
        }
        // The nearest walkable point is itself out of range: no walk can
        // bring the actor within range.
        let gap_too_wide = !within(point, there, goal.range);
        if standing_there
            || gap_too_wide
            || ((arrived || gave_up) && *approach == Some(point))
            || *plans >= MAX_APPROACH_PLANS
        {
            return ApproachStep::Unreachable;
        }
        let Ok(planned) = self.plan_move_party_for(actor, point, errand) else {
            return ApproachStep::Unreachable;
        };
        // An attack or a power does not walk up to a shut door that stands
        // between it and its target: no way into range (ADR-0015 amendment 4).
        if goal.chase && self.path_meets_shut_door(actor, here, &planned.corners, there) {
            return ApproachStep::Unreachable;
        }
        self.begin_move(actor, planned, MoveCause::Action(id), goal.stop);
        *approach = Some(point);
        *plans += 1;
        ApproachStep::Planned
    }

    /// Turns a walk after a target that has moved more than half the act's
    /// range from the point it leads to, so the actor does not go to where the
    /// target was first. This is not a plan of [`MAX_APPROACH_PLANS`]: it needs
    /// the target to move, so it cannot go round in circles on its own, and the
    /// bumps of a walk that creatures hold still count. When no path exists the
    /// walk goes on and its end decides.
    fn chase_target(
        &mut self,
        actor: EntityId,
        id: ActionId,
        goal: &ApproachGoal,
        approach: &mut Option<Position>,
    ) {
        let Some(old) = *approach else {
            return;
        };
        let slack = goal.range / 2;
        if within(old, goal.there, slack) {
            return;
        }
        let point = match self.walkmesh() {
            Some(mesh) => approach::approach_point(mesh, to_mm3(goal.there)).map(from_mm3),
            None => Some(goal.there),
        };
        let Some(point) = point.filter(|p| !within(*p, old, slack)) else {
            return;
        };
        let errand = Some(Errand {
            target: goal.target,
            reach: goal.reach_across.then_some(goal.range),
            is_ordered: crate::ai::safety::ordered_walk(self, actor, id),
        });
        if let Ok(planned) = self.plan_move_party_for(actor, point, errand) {
            let goal_now = planned.goal;
            self.begin_move(actor, planned, MoveCause::Action(id), goal.stop);
            // A walk that creatures hold is still held: the target's shuffling
            // is no progress of the walker's (ADR-0015 amendment 37).
            if let Some(e) = self.entities.get_mut(&actor) {
                e.progress.keep_stall(goal_now);
            }
            *approach = Some(point);
        }
    }

    fn hooks_present(&self, target: EntityId, hooks: &[ScriptHook]) -> Vec<ScriptHook> {
        let Some(o) = self.script.as_deref().and_then(|s| s.objects.get(&target)) else {
            return Vec::new();
        };
        hooks
            .iter()
            .copied()
            .filter(|h| o.hooks.contains_key(h))
            .collect()
    }

    /// A door's or placeable's `Faction` set by a script
    /// (`ChangeToStandardFaction`, ADR-0024 amendment 14). `false` for an
    /// entity that is not a door or placeable with interaction data.
    pub(crate) fn set_object_faction(&mut self, target: EntityId, faction: i32) -> bool {
        let Some(e) = self.entities.get_mut(&target) else {
            return false;
        };
        if !matches!(e.kind, EntityKind::Door | EntityKind::Placeable) {
            return false;
        }
        match e.interact.as_deref_mut() {
            Some(i) => {
                i.faction = Some(faction);
                self.interact_stats.object_faction_changes += 1;
                true
            }
            None => false,
        }
    }

    pub(crate) fn set_open(&mut self, target: EntityId, by: EntityId, open: bool) {
        let tick = self.tick();
        if let Some(i) = self
            .entities
            .get_mut(&target)
            .and_then(|e| e.interact.as_deref_mut())
        {
            i.open = open;
            if open {
                i.last_opened_by = Some(by);
            } else {
                i.last_closed_by = Some(by);
            }
            // An open or a close supersedes the pose a script left:
            // the placeable shows its open flag again.
            let superseded = if open {
                PLACEABLE_STATE_CLOSED
            } else {
                PLACEABLE_STATE_OPEN
            };
            if i.animation_state == superseded {
                i.animation_state = 0;
            }
        }
        self.out.push(CoreEvent::OpenStateChanged {
            tick,
            entity: target,
            open,
            by: Some(by),
        });
        if open {
            self.continue_transition_after_script_open(target);
        }
    }

    /// A locked transition door the party leader just used that a script has
    /// now opened (the failed-to-open hook of the Upper City's cantina door)
    /// carries on into the module change at once, so the player does not
    /// have to click the open door a second time (ADR-0023 amendment 6). The
    /// leader must have been the last to use it and still stand within reach.
    fn continue_transition_after_script_open(&mut self, door: EntityId) {
        let Some(leader) = self.control.leader() else {
            return;
        };
        let used = self.entities.get(&door).is_some_and(|e| {
            e.interact
                .as_deref()
                .is_some_and(|i| i.transition && i.last_used_by == Some(leader))
        });
        if !used || !self.is_locked(door) {
            return;
        }
        let near = match (self.entities.get(&leader), self.entities.get(&door)) {
            (Some(l), Some(d)) => within(l.position, d.position, DOOR_RANGE_MM),
            _ => false,
        };
        if near {
            self.request_door_transition(door);
        }
    }

    /// A mover stopped by a closed door opens it when the door is a plain
    /// one: not static, not a transition or link, not locked (ADR-0015
    /// amendment 4). The open state changes at once, with
    /// its event and the door's `OnOpen` hook, as for an `ActionOpenDoor`;
    /// the door's animation time is not modelled. Returns whether it opened.
    pub(crate) fn auto_open_door(&mut self, mover: EntityId, door: EntityId) -> bool {
        if !self.opens_when_walked_into(door) || self.follower_cannot_open_doors(mover) {
            return false;
        }
        self.set_open(door, mover, true);
        self.run_object_hook(door, ScriptHook::Open);
        true
    }

    /// Queues `hook` of a door or placeable that changed without an act on it
    /// (walked into, or blasted), where it has one.
    pub(crate) fn run_object_hook(&mut self, object: EntityId, hook: ScriptHook) {
        let hooks = self.hooks_present(object, &[hook]);
        let now = self.now();
        for hook in hooks {
            bump(&mut self.interact_stats.hooks, hook_name(hook));
            self.queue_job(
                now,
                Job::Hook {
                    owner: ScriptObject::Entity(object),
                    hook,
                    data: EventData::default(),
                },
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn act(
        &mut self,
        actor: EntityId,
        id: ActionId,
        target: EntityId,
        act: DefaultAction,
        approach_ticks: u64,
        by_player: bool,
        staged: bool,
    ) {
        let tick = self.tick();
        self.stop_own_path(actor, id);
        if actor != target {
            let here = self.entities.get(&actor).map(|e| e.position);
            let there = self.entities.get(&target).map(|e| e.position);
            if let (Some(h), Some(t)) = (here, there)
                && let Some(f) = facing_from_direction(t.x_mm - h.x_mm, t.y_mm - h.y_mm)
                && let Some(e) = self.entities.get_mut(&actor)
            {
                e.facing = f;
            }
        }
        self.pop_front_if(actor, id);
        // A Security attempt, or a key in the party's pack, may open the lock
        // before the act itself (ADR-0030 decision 3).
        let mut act = act;
        let mut unlocked_only = false;
        let mut lock_hooks: Vec<ScriptHook> = Vec::new();
        if act == DefaultAction::Security {
            let clip = match self.entities.get(&target).map(|e| e.kind) {
                Some(EntityKind::Door) => crate::use_actions::trap::UNLOCK_DOOR_CLIP,
                _ => crate::use_actions::trap::UNLOCK_CONTAINER_CLIP,
            };
            self.emit_work_clip(actor, tick.0, clip, None);
            if self.attempt_security(actor, target) == SecurityResult::Opened {
                lock_hooks.push(ScriptHook::Unlock);
                match self.default_action(actor, target) {
                    Ok(next) if next != DefaultAction::Attack => act = next,
                    _ => unlocked_only = true,
                }
            }
        } else if actor != target
            && self.is_locked(target)
            && matches!(
                act,
                DefaultAction::Open | DefaultAction::OpenContainer | DefaultAction::Transition
            )
            && self.try_key(actor, target)
        {
            lock_hooks.push(ScriptHook::Unlock);
        }
        // A lock stops creatures only: a door acting on itself, or a trigger
        // or placeable whose script opens it (a solved puzzle opening a
        // keyless vault door), opens it past the lock.
        let locked = self.is_locked(target)
            && actor != target
            && self.entities.get(&actor).is_some_and(|e| movable(e.kind));
        let data = self.interactable(target).cloned().unwrap_or_default();
        if let Some(i) = self
            .entities
            .get_mut(&target)
            .and_then(|e| e.interact.as_deref_mut())
        {
            // A door that acts on itself (a script's ActionOpenDoor) keeps the
            // user who made it act, so the follow-on rules can still see them.
            if actor != target {
                i.last_used_by = Some(actor);
            }
        }
        let (effect, wanted): (InteractEffect, &[ScriptHook]) = match act {
            DefaultAction::Talk => (InteractEffect::ConversationRequested, &[]),
            DefaultAction::Open if locked => (InteractEffect::Locked, &[ScriptHook::FailToOpen]),
            // An exit run by scripts: `OnOpen` runs, the door stays shut
            // (ADR-0023 amendment 8).
            DefaultAction::Open if data.scripted_exit => {
                if let Some(i) = self
                    .entities
                    .get_mut(&target)
                    .and_then(|e| e.interact.as_deref_mut())
                {
                    i.last_opened_by = Some(actor);
                }
                (InteractEffect::DoorOpened, &[ScriptHook::Open])
            }
            DefaultAction::Open => {
                self.set_open(target, actor, true);
                (InteractEffect::DoorOpened, &[ScriptHook::Open])
            }
            // A lock stops a door from opening; a door a script has already
            // opened (a failed-to-open hook that lets a disguised player in)
            // has nothing left to stop (ADR-0023 amendment 2).
            DefaultAction::Transition if locked && !data.open => {
                (InteractEffect::Locked, &[ScriptHook::FailToOpen])
            }
            DefaultAction::Transition => {
                self.request_door_transition(target);
                (InteractEffect::TransitionRequested, &[])
            }
            DefaultAction::Close if !data.open || self.is_destroyed_door(target) => {
                (InteractEffect::Nothing, &[])
            }
            DefaultAction::Close => {
                self.set_open(target, actor, false);
                (InteractEffect::DoorClosed, &[ScriptHook::Closed])
            }
            DefaultAction::OpenContainer if data.open && !staged => {
                // The panel opens again: the contents are reported again.
                self.push_container_opened(target, actor, true);
                (InteractEffect::ContainerAlreadyOpen, &[ScriptHook::Used])
            }
            // Every click on a container runs its `OnUsed` (KotOR.js):
            // the content starts lock puzzles and theft conversations
            // from it, and writes journal entries.
            DefaultAction::OpenContainer if locked => (
                InteractEffect::Locked,
                &[ScriptHook::FailToOpen, ScriptHook::Used],
            ),
            DefaultAction::OpenContainer => {
                // A staged use asked the placeable to open when it began.
                if !staged {
                    self.set_open(target, actor, true);
                }
                self.interact_stats.containers_opened += 1;
                self.note_container_opened(target, actor);
                (
                    InteractEffect::ContainerOpened,
                    &[ScriptHook::Open, ScriptHook::Used],
                )
            }
            DefaultAction::Security if unlocked_only => (InteractEffect::Unlocked, &[]),
            DefaultAction::Security => (InteractEffect::PickFailed, &[ScriptHook::FailToOpen]),
            _ => (InteractEffect::Used, &[ScriptHook::Used]),
        };
        let mut hooks = self.hooks_present(target, &lock_hooks);
        hooks.extend(self.hooks_present(target, wanted));
        bump(&mut self.interact_stats.acts, effect_name(effect));
        self.out.push(CoreEvent::InteractionCompleted {
            tick,
            action: id,
            actor,
            target,
            act,
            effect,
            approach_ticks,
            hooks: hooks.clone(),
        });
        let now = self.now();
        for hook in hooks {
            bump(&mut self.interact_stats.hooks, hook_name(hook));
            self.queue_job(
                now,
                Job::Hook {
                    owner: ScriptObject::Entity(target),
                    hook,
                    data: EventData::default(),
                },
            );
        }
        if act == DefaultAction::Talk && by_player {
            self.player_talk(actor, target);
        } else if act == DefaultAction::Talk {
            self.action_start_conversation(
                ScriptObject::Entity(actor),
                Some(ScriptObject::Entity(target)),
                "",
                false,
                false,
            );
        }
    }
}

impl World {
    /// A useable placeable's action: a container opens; else one with a
    /// conversation talks **unless it has a loaded `OnUsed` script**, which
    /// then decides (the script starts the conversation itself, or another
    /// one, or none); else it is used.
    fn placeable_action(&self, id: EntityId, i: &Interactable) -> DefaultAction {
        if i.has_inventory {
            DefaultAction::OpenContainer
        } else if i.conversation.is_some() && !self.has_script_hook(id, ScriptHook::Used) {
            DefaultAction::Talk
        } else {
            DefaultAction::Use
        }
    }
}

impl World {
    /// Sets a door's or container's open state without an event (tests and
    /// tools only).
    #[doc(hidden)]
    pub fn test_set_open(&mut self, id: EntityId, open: bool) {
        if let Some(i) = self
            .entities
            .get_mut(&id)
            .and_then(|e| e.interact.as_deref_mut())
        {
            i.open = open;
        }
    }

    /// Gives `id`'s model the clips `names` (each one second long) in the
    /// script animation timing; false when scripts are off (tests only).
    #[doc(hidden)]
    pub fn test_set_model_clips(&mut self, id: EntityId, names: &[&str]) -> bool {
        let Some(script) = self.script.as_deref_mut() else {
            return false;
        };
        let anims = crate::script::animation::ModelAnimations::from_lengths(
            names.iter().map(|n| ((*n).to_owned(), 1.0)),
        );
        script.animations.insert(id, std::sync::Arc::new(anims));
        true
    }

    /// Sets a placeable's `AnimationState` (tests and tools only).
    #[doc(hidden)]
    pub fn test_set_animation_state(&mut self, id: EntityId, state: u8) {
        if let Some(i) = self
            .entities
            .get_mut(&id)
            .and_then(|e| e.interact.as_deref_mut())
        {
            i.animation_state = state;
        }
    }

    /// Sets whether a door or placeable holds an inventory (tests only).
    #[doc(hidden)]
    pub fn test_set_has_inventory(&mut self, id: EntityId, has: bool) {
        if let Some(i) = self
            .entities
            .get_mut(&id)
            .and_then(|e| e.interact.as_deref_mut())
        {
            i.has_inventory = has;
        }
    }

    /// Marks a door or placeable destroyed by damage, with no event, hook or
    /// open change (tests and tools only); one with no hit points gets one.
    #[doc(hidden)]
    pub fn test_set_destroyed(&mut self, id: EntityId) {
        if let Some(i) = self
            .entities
            .get_mut(&id)
            .and_then(|e| e.interact.as_deref_mut())
        {
            let d = i.durability.get_or_insert(crate::Durability {
                max_hp: 1,
                hp: 0,
                hardness: 0,
                min_one_hp: false,
                destroyed: true,
            });
            d.hp = 0;
            d.destroyed = true;
        }
    }

    /// Closes an open container at once, with its event and its `OnClosed`
    /// hook, which reads the container's last disturbance (ADR-0045
    /// amendment 1). The caller has checked that it is an open container.
    pub(crate) fn close_container_now(&mut self, container: EntityId, by: EntityId) {
        self.set_open(container, by, false);
        let item = self
            .entities
            .get(&container)
            .and_then(|e| e.interact.as_deref())
            .and_then(|i| i.last_disturbed);
        let now = self.now();
        for hook in self.hooks_present(container, &[ScriptHook::Closed]) {
            bump(&mut self.interact_stats.hooks, hook_name(hook));
            self.queue_job(
                now,
                Job::Hook {
                    owner: ScriptObject::Entity(container),
                    hook,
                    data: EventData {
                        item,
                        ..EventData::default()
                    },
                },
            );
        }
    }

    /// Closes an open door at once, with its event and its `OnClosed` hook,
    /// as an `ActionCloseDoor` would when the actor stood at the door
    /// (`YavinHackCloseDoor`). `by` is whoever asked
    /// (the door itself when no creature did). Returns whether the door was
    /// open and plain: not a door, or one already closed, changes nothing.
    pub(crate) fn close_door_now(&mut self, door: EntityId, by: EntityId) -> bool {
        let open = self.entities.get(&door).is_some_and(|e| {
            e.kind == EntityKind::Door && e.interact.as_deref().is_some_and(|i| i.open)
        });
        if !open || self.is_destroyed_door(door) {
            return false;
        }
        self.set_open(door, by, false);
        let hooks = self.hooks_present(door, &[ScriptHook::Closed]);
        let now = self.now();
        for hook in hooks {
            bump(&mut self.interact_stats.hooks, hook_name(hook));
            self.queue_job(
                now,
                Job::Hook {
                    owner: ScriptObject::Entity(door),
                    hook,
                    data: EventData::default(),
                },
            );
        }
        true
    }
}
