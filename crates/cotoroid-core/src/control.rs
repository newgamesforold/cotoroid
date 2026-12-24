// SPDX-License-Identifier: GPL-3.0-or-later

//! Control authority (ADR-0014): which actor the player controls, which
//! actors the player may command, and which command classes content has
//! locked.
//!
//! The state is gameplay state: it is part of the world (and of a Cotoroid
//! save, ADR-0014 decision 7), it is reported in every snapshot as a
//! [`ControlView`], and every player command is validated against it in
//! phase 1 of the tick (`World::step`). Input focus (menus, widgets, camera
//! drag) is frontend state and never reaches the core.
//!
//! # Locks
//!
//! Locks are independent: each [`LockKind`] has its own scope (the command
//! classes it blocks) and its own release rule, and releasing one never
//! releases another. The scope of each kind is one row of [`scope_of`]:
//!
//! | Kind | Source | Scope | Release |
//! |---|---|---|---|
//! | `NoClicks` | `NoClicksFor(f)` | [`NO_CLICKS_SCOPE`] (`Movement`, `Interaction`; provisional) | phase 1 of the first tick at or after `until` |
//! | `RestrictMode` | `SetPlayerRestrictMode(n != 0)` | [`RESTRICT_MODE_SCOPE`] (empty: blocks nothing yet) | `SetPlayerRestrictMode(0)` |
//!
//! Nothing here reads a clock or iterates a hash container.

use std::collections::BTreeMap;

use cotoroid_protocol::{
    CameraOwner, CommandClass, ControlView, EntityId, LockKind, LockView, PlayContext, RejectReason,
};

/// The scope of a `NoClicks` lock (`NoClicksFor`): **provisional**
/// `{Movement, Interaction}`, the conservative side (ADR-0014 decisions 2 and
/// 4). In the original game movement and interaction
/// lock independently during scripted sequences, depending on the script,
/// but not which scope each lock source has (medium confidence, not yet
/// checked against the original game). KotOR.js blocks GUI clicks only
/// (`NWScriptDefK1.ts` L8998-9004). A leader who can walk out of a scripted
/// moment is a softlock risk; a leader who cannot walk for a few seconds is
/// not. A probe result changes this one row and the tests of this scope.
pub const NO_CLICKS_SCOPE: &[CommandClass] = &[CommandClass::Movement, CommandClass::Interaction];

/// The scope of a `RestrictMode` lock (`SetPlayerRestrictMode`): empty. No
/// reference engine enforces the restrict mode and its effect in the
/// original is unknown, so the lock is stored, reported and counted, and
/// blocks nothing until evidence decides (ADR-0014 decision 2).
pub const RESTRICT_MODE_SCOPE: &[CommandClass] = &[];

/// The scope of a lock kind (one table row per kind; see the module docs).
#[must_use]
pub fn scope_of(kind: LockKind) -> &'static [CommandClass] {
    match kind {
        LockKind::NoClicks => NO_CLICKS_SCOPE,
        // `LockKind` is non-exhaustive: an unknown kind blocks nothing.
        _ => RESTRICT_MODE_SCOPE,
    }
}

/// Whether the play context permits a command of this class (ADR-0014
/// decision 3, step 5; the context table of ADR-0018 decision 7):
///
/// | Context | `Movement` | `Interaction` | `Dialogue` | no class |
/// |---|---|---|---|---|
/// | `World` | yes | yes | no (`NoConversation`, checked first) | yes |
/// | `Conversation` | no | no | yes | yes |
/// | `PartySelection` (v11) | no | no | no | yes |
/// | `GalaxyMap` (v25) | no | no | no | yes |
/// | `Pazaak` (v30) | no | no | no | yes |
/// | `Minigame` (v36) | no | no | no | yes |
///
/// A conversation is the "conversation lock" of ADR-0014 decision 5: the
/// context row refuses movement and interaction, and it ends with the
/// conversation. A `Steer` with `Gait::Stop` is not checked against the
/// context (ADR-0015 amendment 1), so releasing a key always works.
/// Minigames add rows when they exist.
#[must_use]
pub fn context_permits(context: PlayContext, class: Option<CommandClass>) -> bool {
    match context {
        PlayContext::World => class != Some(CommandClass::Dialogue),
        PlayContext::Conversation { .. } => {
            matches!(class, None | Some(CommandClass::Dialogue))
        }
        // (v11) A modal screen takes only the commands without a class.
        PlayContext::PartySelection
        | PlayContext::GalaxyMap
        | PlayContext::UpgradeScreen
        | PlayContext::SwoopUpgradeScreen
        | PlayContext::Pazaak
        | PlayContext::Minigame { .. } => class.is_none(),
        // Non-exhaustive: a context this code does not know refuses.
        #[allow(unreachable_patterns)]
        _ => false,
    }
}

/// When a lock is released.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum LockRelease {
    /// In phase 1 of the first tick at or after this tick.
    AtTick(u64),
    /// Only by the call that set it (for example `SetPlayerRestrictMode(0)`).
    Explicit,
}

/// One active lock.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Lock {
    /// The command classes it blocks, sorted, without duplicates.
    pub scope: Vec<CommandClass>,
    /// Its release rule.
    pub release: LockRelease,
}

impl Lock {
    /// Whether the lock blocks commands of `class`.
    #[must_use]
    pub fn blocks(&self, class: CommandClass) -> bool {
        self.scope.contains(&class)
    }
}

/// What taking a lock did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Acquired {
    /// The lock was not held and is now.
    New,
    /// The lock was held and its release moved later.
    Extended,
    /// The lock was held until at least as late; nothing changed.
    Unchanged,
}

/// The core's control state (ADR-0014 decision 2).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ControlState {
    leader: Option<EntityId>,
    party: Vec<EntityId>,
    solo: bool,
    context: PlayContext,
    locks: BTreeMap<LockKind, Lock>,
    /// The value of the last `SetPlayerRestrictMode`.
    restrict_mode: i32,
    /// Who owns the camera (ADR-0014 decision 9).
    camera: CameraOwner,
    /// A modal screen is open (v11): the context stays [`PlayContext::PartySelection`]
    /// until it closes, whatever else asks for the world context.
    screen_open: bool,
}

impl Default for ControlState {
    fn default() -> Self {
        Self {
            leader: None,
            party: Vec::new(),
            solo: false,
            context: PlayContext::World,
            locks: BTreeMap::new(),
            restrict_mode: 0,
            camera: CameraOwner::Player,
            screen_open: false,
        }
    }
}

impl ControlState {
    /// A party of one: `leader` leads it, in the world context, unlocked.
    #[must_use]
    pub fn party_of_one(leader: EntityId) -> Self {
        Self {
            leader: Some(leader),
            party: vec![leader],
            ..Self::default()
        }
    }

    /// A party led by `leader` (added to `party` if missing), in the world
    /// context, unlocked. For the party system and tests; module loading uses
    /// [`ControlState::party_of_one`].
    #[must_use]
    pub fn with_party(leader: EntityId, mut party: Vec<EntityId>) -> Self {
        if !party.contains(&leader) {
            party.insert(0, leader);
        }
        Self {
            leader: Some(leader),
            party,
            ..Self::default()
        }
    }

    /// The leader.
    #[must_use]
    pub fn leader(&self) -> Option<EntityId> {
        self.leader
    }

    /// The party in order.
    #[must_use]
    pub fn party(&self) -> &[EntityId] {
        &self.party
    }

    /// Whether `id` is a party member.
    #[must_use]
    pub fn in_party(&self, id: EntityId) -> bool {
        self.party.contains(&id)
    }

    /// Solo mode.
    #[must_use]
    pub fn solo(&self) -> bool {
        self.solo
    }

    /// The play context.
    #[must_use]
    pub fn context(&self) -> PlayContext {
        self.context
    }

    /// Who owns the camera.
    #[must_use]
    pub fn camera(&self) -> CameraOwner {
        self.camera
    }

    /// Sets the play context (the dialogue runtime).
    pub(crate) fn set_context(&mut self, context: PlayContext) {
        if self.screen_open && context == PlayContext::World {
            return;
        }
        self.context = context;
    }

    /// Opens a modal screen: the context becomes `context` (the party
    /// selection or the galaxy map) until [`Self::close_screen`].
    pub(crate) fn open_screen(&mut self, context: PlayContext) {
        self.screen_open = true;
        self.context = context;
    }

    /// Closes the screen; the context returns to the world.
    pub(crate) fn close_screen(&mut self) {
        self.screen_open = false;
        self.context = PlayContext::World;
    }

    /// Whether a modal screen is open.
    #[must_use]
    pub fn screen_open(&self) -> bool {
        self.screen_open
    }

    /// Sets the camera owner (the dialogue runtime).
    pub(crate) fn set_camera(&mut self, camera: CameraOwner) {
        self.camera = camera;
    }

    /// The active locks.
    #[must_use]
    pub fn locks(&self) -> &BTreeMap<LockKind, Lock> {
        &self.locks
    }

    /// The stored restrict mode (`GetPlayerRestrictMode`).
    #[must_use]
    pub fn restrict_mode(&self) -> i32 {
        self.restrict_mode
    }

    /// The first active lock, in [`LockKind`] order, whose scope contains
    /// `class`.
    #[must_use]
    pub fn blocking(&self, class: CommandClass) -> Option<LockKind> {
        self.locks
            .iter()
            .find(|(_, lock)| lock.blocks(class))
            .map(|(kind, _)| *kind)
    }

    /// Steps 5 and 6 of the ADR-0014 validation for a command of `class`.
    ///
    /// # Errors
    ///
    /// `WrongContext` when the context refuses the class, `InputLocked` when
    /// a lock blocks it. A command without a class is never blocked.
    pub fn check_class(&self, class: Option<CommandClass>) -> Result<(), RejectReason> {
        if !context_permits(self.context, class) {
            return Err(RejectReason::WrongContext);
        }
        match class.and_then(|c| self.blocking(c)) {
            Some(kind) => Err(RejectReason::InputLocked(kind)),
            None => Ok(()),
        }
    }

    /// Takes `kind` with `scope` until `release`. A lock that is already
    /// held keeps the later of the two release ticks: a later call extends
    /// a `NoClicks` lock and never shortens it (a choice, pinned by
    /// `no_clicks_for_extends_and_never_shortens`); its scope is replaced.
    pub fn acquire(
        &mut self,
        kind: LockKind,
        scope: &[CommandClass],
        release: LockRelease,
    ) -> Acquired {
        let mut scope = scope.to_vec();
        scope.sort_unstable();
        scope.dedup();
        match self.locks.get_mut(&kind) {
            None => {
                self.locks.insert(kind, Lock { scope, release });
                Acquired::New
            }
            Some(lock) => {
                lock.scope = scope;
                let later = match (lock.release, release) {
                    (LockRelease::AtTick(old), LockRelease::AtTick(new)) => new > old,
                    (LockRelease::AtTick(_), LockRelease::Explicit) => true,
                    (LockRelease::Explicit, _) => false,
                };
                if later {
                    lock.release = release;
                    Acquired::Extended
                } else {
                    Acquired::Unchanged
                }
            }
        }
    }

    /// Releases `kind`. Returns whether it was held.
    pub fn release(&mut self, kind: LockKind) -> bool {
        self.locks.remove(&kind).is_some()
    }

    /// Releases every lock whose release tick is at or before `now`, in
    /// [`LockKind`] order, and returns their kinds.
    pub fn expire(&mut self, now: u64) -> Vec<LockKind> {
        let due: Vec<LockKind> = self
            .locks
            .iter()
            .filter(|(_, l)| matches!(l.release, LockRelease::AtTick(t) if t <= now))
            .map(|(k, _)| *k)
            .collect();
        for kind in &due {
            self.locks.remove(kind);
        }
        due
    }

    /// Stores the restrict mode and returns whether the `RestrictMode` lock
    /// was taken (`Some(true)`), released (`Some(false)`) or unchanged.
    pub fn set_restrict_mode(&mut self, value: i32) -> Option<bool> {
        self.restrict_mode = value;
        let held = self.locks.contains_key(&LockKind::RestrictMode);
        match (value != 0, held) {
            (true, false) => {
                self.acquire(
                    LockKind::RestrictMode,
                    scope_of(LockKind::RestrictMode),
                    LockRelease::Explicit,
                );
                Some(true)
            }
            (false, true) => {
                self.release(LockKind::RestrictMode);
                Some(false)
            }
            _ => None,
        }
    }

    /// Makes `id` the leader. It must be a member (the caller checks).
    pub(crate) fn set_leader(&mut self, id: EntityId) {
        if self.party.contains(&id) {
            self.leader = Some(id);
        }
    }

    /// Appends `id` to the party in join order. Returns `false` when it is
    /// already a member.
    pub(crate) fn push_member(&mut self, id: EntityId) -> bool {
        if self.party.contains(&id) {
            return false;
        }
        self.party.push(id);
        if self.leader.is_none() {
            self.leader = Some(id);
        }
        true
    }

    /// Takes `id` out of the party. Returns `false` when it was no member.
    /// If it led, the first remaining member leads (the caller reports the
    /// change).
    pub(crate) fn drop_member(&mut self, id: EntityId) -> bool {
        let before = self.party.len();
        self.party.retain(|p| *p != id);
        if self.leader == Some(id) {
            self.leader = self.party.first().copied();
        }
        self.party.len() != before
    }

    /// Switches solo mode.
    pub(crate) fn set_solo(&mut self, solo: bool) {
        self.solo = solo;
    }

    /// Removes a destroyed entity from the party (the leader is never
    /// destroyed: the player cannot be).
    pub(crate) fn forget(&mut self, id: EntityId) {
        self.party.retain(|p| *p != id);
        if self.leader == Some(id) {
            self.leader = self.party.first().copied();
        }
    }

    /// The view every snapshot carries.
    #[must_use]
    pub fn view(&self) -> ControlView {
        ControlView {
            leader: self.leader,
            party: self.party.clone(),
            solo: self.solo,
            context: self.context,
            locks: self
                .locks
                .iter()
                .map(|(kind, lock)| LockView {
                    kind: *kind,
                    blocks: lock.scope.clone(),
                })
                .collect(),
            camera: self.camera,
        }
    }
}

/// Counters of player commands and locks (tooling; not part of the
/// determinism hash, which covers events and snapshots).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ControlStats {
    /// Command results by outcome: `accepted`, `superseded`, and
    /// `rejected:<reason>` (snake case).
    pub results: BTreeMap<String, u64>,
    /// Locks taken (not held before), by kind.
    pub locks_taken: BTreeMap<String, u64>,
    /// Lock calls that extended a held lock, by kind.
    pub locks_extended: BTreeMap<String, u64>,
    /// Lock calls that changed nothing (already held until later), by kind.
    pub locks_unchanged: BTreeMap<String, u64>,
    /// Locks released, by kind.
    pub locks_released: BTreeMap<String, u64>,
    /// Steers ended by a `SteerStopped` event, by reason.
    pub steer_stops: BTreeMap<String, u64>,
    /// Ticks in which a steered actor stood off the walkable mesh and did
    /// not move.
    pub steer_off_mesh_ticks: u64,
    /// Steering steps that were clipped at a blocking edge (and slid).
    pub steer_slides: u64,
    /// Steering steps stopped by a second block.
    pub steer_second_blocks: u64,
}

/// A stable snake-case name of a lock kind (counters, CLI).
#[must_use]
pub fn lock_name(kind: LockKind) -> &'static str {
    match kind {
        LockKind::NoClicks => "no_clicks",
        LockKind::RestrictMode => "restrict_mode",
        _ => "other",
    }
}

/// A stable snake-case name of a reject reason (counters, CLI).
#[must_use]
pub fn reject_name(reason: RejectReason) -> String {
    match reason {
        RejectReason::UnknownEntity => "unknown_entity".into(),
        RejectReason::TargetOutOfBounds => "target_out_of_bounds".into(),
        RejectReason::UnsupportedCommand => "unsupported_command".into(),
        RejectReason::TargetOffMesh => "target_off_mesh".into(),
        RejectReason::EntityOffMesh => "entity_off_mesh".into(),
        RejectReason::Unreachable => "unreachable".into(),
        RejectReason::NotMovable => "not_movable".into(),
        RejectReason::NotCommandable => "not_commandable".into(),
        RejectReason::NotInParty => "not_in_party".into(),
        RejectReason::NotLeader => "not_leader".into(),
        RejectReason::OrdersFull => "orders_full".into(),
        RejectReason::InputLocked(kind) => format!("input_locked:{}", lock_name(kind)),
        RejectReason::WrongContext => "wrong_context".into(),
        RejectReason::NoConversation => "no_conversation".into(),
        RejectReason::NotAwaitingReply => "not_awaiting_reply".into(),
        RejectReason::StaleNode => "stale_node".into(),
        RejectReason::NoSuchReply => "no_such_reply".into(),
        RejectReason::NotSkippable => "not_skippable".into(),
        RejectReason::DialoguePaused => "dialogue_paused".into(),
        RejectReason::UnknownTarget => "unknown_target".into(),
        RejectReason::CannotInteract(u) => {
            format!("cannot_interact:{}", crate::interact::unavailable_name(u))
        }
        RejectReason::CannotAttack(r) => {
            format!("cannot_attack:{}", crate::combat::refusal_name(r))
        }
        RejectReason::ActorDead => "actor_dead".into(),
        RejectReason::NotWhilePaused => "not_while_paused".into(),
        RejectReason::CannotTake(r) => format!(
            "cannot_take:{}",
            crate::items::commands::take_refusal_name(r)
        ),
        RejectReason::CannotEquip(r) => format!(
            "cannot_equip:{}",
            crate::items::commands::equip_refusal_name(r)
        ),
        RejectReason::CannotLevelUp(r) => {
            format!("cannot_level_up:{}", crate::levelup::refusal_name(r))
        }
        RejectReason::CannotRest(r) => {
            format!("cannot_rest:{}", crate::survival::rest_refusal_name(r))
        }
        RejectReason::CannotUse(r) => {
            format!("cannot_use:{}", crate::use_actions::use_refusal_name(r))
        }
        RejectReason::CannotCast(r) => {
            format!("cannot_cast:{}", crate::use_actions::cast_refusal_name(r))
        }
        RejectReason::CannotUseSkill(r) => format!(
            "cannot_use_skill:{}",
            crate::use_actions::skill_refusal_name(r)
        ),
        RejectReason::CannotTrap(r) => {
            format!(
                "cannot_trap:{}",
                crate::use_actions::trap::trap_refusal_name(r)
            )
        }
        RejectReason::CannotUnlock(r) => {
            format!("cannot_unlock:{}", crate::use_actions::lock_refusal_name(r))
        }
        RejectReason::CannotStealth(r) => {
            format!("cannot_stealth:{}", crate::stealth::refusal_name(r))
        }
        RejectReason::NoPartySelection => "no_party_selection".into(),
        RejectReason::CannotChooseParty(r) => format!(
            "cannot_choose_party:{}",
            crate::party::choice_refusal_name(r)
        ),
        RejectReason::NoGalaxyMap => "no_galaxy_map".into(),
        RejectReason::NoPazaakMatch => "no_pazaak_match".into(),
        RejectReason::NoMinigame => "no_minigame".into(),
        RejectReason::CannotPlayMinigame(r) => {
            format!("cannot_play_minigame:{}", crate::minigame::refusal_name(r))
        }
        RejectReason::CannotPlayPazaak(r) => {
            format!("cannot_play_pazaak:{}", crate::pazaak::refusal_name(r))
        }
        RejectReason::CannotChoosePlanet(r) => format!(
            "cannot_choose_planet:{}",
            crate::galaxy::planet_refusal_name(r)
        ),
        RejectReason::CannotTransit(r) => {
            format!("cannot_transit:{}", crate::transit::transit_refusal_name(r))
        }
        RejectReason::NoUpgradeScreen => "no_upgrade_screen".into(),
        RejectReason::NoSwoopUpgradeScreen => "no_swoop_upgrade_screen".into(),
        RejectReason::CannotEquipSwoopPart(r) => format!(
            "cannot_equip_swoop_part:{}",
            crate::minigame::swoop_refusal_name(r)
        ),
        RejectReason::CannotSetForm(r) => format!("cannot_set_form:{r:?}").to_ascii_lowercase(),
        RejectReason::CannotUpgrade(r) => {
            format!("cannot_upgrade:{}", crate::items::upgrades::refusal_name(r))
        }
        _ => "other".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locks_are_independent_and_ordered() {
        let mut c = ControlState::party_of_one(EntityId::new(0, 0));
        assert_eq!(
            c.acquire(
                LockKind::RestrictMode,
                &[CommandClass::Interaction],
                LockRelease::Explicit
            ),
            Acquired::New
        );
        assert_eq!(c.blocking(CommandClass::Movement), None);
        assert_eq!(
            c.blocking(CommandClass::Interaction),
            Some(LockKind::RestrictMode)
        );
        c.acquire(
            LockKind::NoClicks,
            &[CommandClass::Movement, CommandClass::Movement],
            LockRelease::AtTick(5),
        );
        assert_eq!(
            c.locks()[&LockKind::NoClicks].scope,
            [CommandClass::Movement]
        );
        assert_eq!(c.expire(4), Vec::<LockKind>::new());
        assert_eq!(c.expire(5), vec![LockKind::NoClicks]);
        assert!(c.locks().contains_key(&LockKind::RestrictMode));
        let view = c.view();
        assert_eq!(view.locks.len(), 1);
        assert_eq!(view.locks[0].blocks, [CommandClass::Interaction]);
    }

    #[test]
    fn at_tick_locks_never_shorten() {
        let mut c = ControlState::default();
        let k = LockKind::NoClicks;
        assert_eq!(
            c.acquire(k, NO_CLICKS_SCOPE, LockRelease::AtTick(10)),
            Acquired::New
        );
        assert_eq!(
            c.acquire(k, NO_CLICKS_SCOPE, LockRelease::AtTick(5)),
            Acquired::Unchanged
        );
        assert_eq!(
            c.acquire(k, NO_CLICKS_SCOPE, LockRelease::AtTick(20)),
            Acquired::Extended
        );
        assert_eq!(c.locks()[&k].release, LockRelease::AtTick(20));
    }

    #[test]
    fn restrict_mode_takes_and_releases_its_lock() {
        let mut c = ControlState::default();
        assert_eq!(c.set_restrict_mode(3), Some(true));
        assert_eq!(c.set_restrict_mode(1), None);
        assert_eq!(c.restrict_mode(), 1);
        assert_eq!(c.check_class(Some(CommandClass::Movement)), Ok(()));
        assert_eq!(c.set_restrict_mode(0), Some(false));
        assert!(c.locks().is_empty());
    }

    /// The context table of ADR-0018 decision 7, one assertion per cell.
    #[test]
    fn the_context_row_refuses_world_commands() {
        use CommandClass::{Dialogue, Interaction, Movement};
        let c = PlayContext::Minigame {
            kind: cotoroid_protocol::MinigameKind::Race,
        };
        assert!(!context_permits(c, Some(Movement)));
        assert!(!context_permits(c, Some(Interaction)));
        assert!(!context_permits(c, Some(Dialogue)));
        assert!(context_permits(c, None));
        let mut s = ControlState::party_of_one(EntityId::new(0, 0));
        s.set_context(c);
        assert_eq!(
            s.check_class(Some(Movement)),
            Err(RejectReason::WrongContext)
        );
    }

    #[test]
    fn context_table_rows_adr_0018() {
        use CommandClass::{Dialogue, Interaction, Movement};
        let conversation = PlayContext::Conversation {
            owner: cotoroid_protocol::ScriptObject::Area,
            speaker: None,
        };
        let rows = [
            (PlayContext::World, [true, true, false, true]),
            (conversation, [false, false, true, true]),
        ];
        for (context, expected) in rows {
            let got = [
                context_permits(context, Some(Movement)),
                context_permits(context, Some(Interaction)),
                context_permits(context, Some(Dialogue)),
                context_permits(context, None),
            ];
            assert_eq!(got, expected, "{context:?}");
        }
        let mut c = ControlState::party_of_one(EntityId::new(0, 0));
        c.set_context(conversation);
        assert_eq!(
            c.check_class(Some(Movement)),
            Err(RejectReason::WrongContext)
        );
        assert_eq!(c.check_class(Some(Dialogue)), Ok(()));
        assert_eq!(c.view().camera, CameraOwner::Player);
        c.set_camera(CameraOwner::Content);
        assert_eq!(c.view().camera, CameraOwner::Content);
    }

    #[test]
    fn reject_names_are_distinct() {
        let names = [
            RejectReason::UnknownEntity,
            RejectReason::TargetOutOfBounds,
            RejectReason::UnsupportedCommand,
            RejectReason::TargetOffMesh,
            RejectReason::EntityOffMesh,
            RejectReason::Unreachable,
            RejectReason::NotMovable,
            RejectReason::NotCommandable,
            RejectReason::NotInParty,
            RejectReason::NotLeader,
            RejectReason::OrdersFull,
            RejectReason::InputLocked(LockKind::NoClicks),
            RejectReason::InputLocked(LockKind::RestrictMode),
            RejectReason::WrongContext,
            RejectReason::NoConversation,
            RejectReason::NotAwaitingReply,
            RejectReason::StaleNode,
            RejectReason::NoSuchReply,
            RejectReason::NotSkippable,
            RejectReason::DialoguePaused,
        ]
        .map(reject_name);
        let mut sorted = names.to_vec();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), names.len());
    }
}
