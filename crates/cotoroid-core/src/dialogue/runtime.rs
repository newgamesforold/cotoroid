// SPDX-License-Identifier: GPL-3.0-or-later

//! The conversation state machine on the world (ADR-0018 decisions 3 to 8).
//!
//! # Dialogue phase (phase 6 of the tick), in this order
//!
//! 1. A conversation whose owner or listener no longer exists is aborted
//!    (`OwnerGone`; no script can run with a missing `OBJECT_SELF`).
//! 2. The player's accepted command of this tick: `AbortConversation`
//!    aborts (the abort script runs); `SelectReply` takes the reply. A skip or
//!    reply accepted in phase 1 is dropped when a script paused the
//!    conversation in the same tick (ADR-0018 amendment 2).
//! 3. Otherwise the line timer: a `SkipNode` ends the line now; else it
//!    counts down one tick and the line ends at zero. A pause keeps the line
//!    from ending; it still counts down unless the line is timed by a camera
//!    clip (ADR-0018 amendment 16), and a line whose time ran out while
//!    paused ends at the first unpaused tick. When the
//!    line ends: no offered reply ends the conversation (`Finished`); a
//!    single offered reply without text is taken automatically; otherwise
//!    the replies are awaited (`DialogueAwaitingReply`).
//! 4. A start requested during this tick (and no conversation in progress
//!    now) starts: `DialogueStarted`, then the first starting entry whose
//!    condition passes is entered, or the conversation ends
//!    (`NoStartingEntry`).
//!
//! # Entering an entry
//!
//! The node id advances; the speaker and listener are resolved by tag; in a
//! cinematic conversation they turn to face each other unless locked; the
//! entry's quest fields are applied; its script runs; then the conditions
//! of its replies run in list order and the passing ones are stored as the
//! offered list; the line's length is computed; `DialogueNodeEntered` and
//! `DialogueCamera` are emitted. A camera the entry's script placed at once
//! (`SetDialogPlaceableCamera`) is the entry's shot, whatever its own angle
//! (ADR-0018 amendment 42).
//!
//! # Taking a reply
//!
//! `DialogueReplyChosen`; the reply's quest fields; its script; then the
//! first of its next entries whose condition passes is entered, or the
//! conversation ends (`Finished`).
//!
//! Every script of a conversation (conditions included) runs with the
//! conversation's owner as `OBJECT_SELF`. A condition that aborts, runs out
//! of instructions, is missing or returns no `int` counts as false, is
//! counted and emits `DialogueConditionFailed`.

use std::collections::BTreeSet;
use std::sync::Arc;

use cotoroid_formats::dlg::DlgNode;
use cotoroid_protocol::{
    CameraOwner, CameraShot, ConditionFailure, ConversationId, CoreCommand, CoreEvent,
    DialogueEndReason, DialogueKind, DialogueNodeId, DialoguePhase, DialogueRefusal,
    DialogueScript, DialogueStartSource, DialogueText, DialogueTextView, DialogueView, EntityId,
    EntityKind, JournalSource, NodeTiming, PlayContext, Query, QueryResult, RejectReason,
    ScriptHook, ScriptObject, ScriptSource, SteerStopReason, Tick,
};

use super::library::{DialogueLibrary, LoadedDialogue};
use super::text::{TalkTable, resolve, text_chars};
use super::{
    Conversation, DEFAULT_LINE_TICKS, DELAY_NONE, DialogHook, DialogueInput, DialogueState,
    FACING_HANDOVER_TICKS, FACING_RESTORE_RADIUS_MM, FacingRestore, LISTENER_PLAYER_TAG, LastPick,
    LineRoles, SPEAKER_OWNER_TAG, StartRequest, ms_to_ticks, text_ticks,
};
use crate::angle::facing_from_direction;
use crate::script::animation::ModelAnimations;
use crate::script::read_trace::{ReadCall, ReadTrace};
use crate::script::{EventData, RunEnd};
use crate::world::World;

/// The `CameraAngle` of a placeable (static) camera shot
/// (`SetDialogPlaceableCamera`; KotOR.js `DLGCameraAngle` 6).
pub const PLACEABLE_CAMERA_ANGLE: u32 = 6;

fn bump(map: &mut std::collections::BTreeMap<String, u64>, key: &str) {
    *map.entry(key.to_owned()).or_insert(0) += 1;
}

fn refusal_name(r: DialogueRefusal) -> &'static str {
    match r {
        DialogueRefusal::Busy => "busy",
        DialogueRefusal::Missing => "missing",
        DialogueRefusal::NoParticipant => "no_participant",
        _ => "other",
    }
}

/// A stable snake-case name of an end reason (counters, CLI).
#[must_use]
pub fn end_reason_name(r: DialogueEndReason) -> &'static str {
    match r {
        DialogueEndReason::Finished => "finished",
        DialogueEndReason::NoStartingEntry => "no_starting_entry",
        DialogueEndReason::PlayerAbort => "player_abort",
        DialogueEndReason::OwnerGone => "owner_gone",
        DialogueEndReason::ContentChanged => "content_changed",
        _ => "other",
    }
}

/// A stable snake-case name of a timing source (counters, CLI).
#[must_use]
pub fn timing_name(t: NodeTiming) -> &'static str {
    match t {
        NodeTiming::VoiceOver => "voice_over",
        NodeTiming::Delay => "delay",
        NodeTiming::Text => "text",
        NodeTiming::Default => "default",
        NodeTiming::CameraAnimation => "camera_animation",
        _ => "other",
    }
}

/// A blank line, which the original ends at once: no
/// voice-over or sound named, `WaitFlags` 0, no explicit `Delay` (checked
/// before this), and text known to be empty: none at all, no string
/// reference and no embedded text, or a text of no characters. A string
/// reference whose length is unknown (no talk table) is not blank.
fn blank_line(node: &cotoroid_formats::dlg::DlgNode, chars: Option<u64>) -> bool {
    let named = |r: &Option<cotoroid_formats::gff::ResRef>| {
        r.as_ref().is_some_and(|r| !r.as_str().is_empty())
    };
    let no_text = match node.text.as_ref() {
        None => true,
        Some(t) => {
            chars == Some(0)
                || (t.strref.is_none() && t.substrings.iter().all(|s| s.text.is_empty()))
        }
    };
    !named(&node.vo_resref) && !named(&node.sound) && node.wait_flags.unwrap_or(0) == 0 && no_text
}

fn failure_name(f: ConditionFailure) -> &'static str {
    match f {
        ConditionFailure::Aborted => "aborted",
        ConditionFailure::BudgetExhausted => "budget_exhausted",
        ConditionFailure::ProgramMissing => "program_missing",
        ConditionFailure::NoValue => "no_value",
        ConditionFailure::Refused => "refused",
        _ => "other",
    }
}

fn text_of(node: &DlgNode) -> DialogueText {
    super::library::node_text(node)
}

impl World {
    /// (ADR-0033 amendment 3) The model `entity` is shown with, lowercase: the
    /// stunt model of a `StuntList` entry that names none. `None` for what has
    /// no body model (a placeable, a creature without a row).
    fn own_stunt_model(&self, entity: EntityId) -> Option<String> {
        // The body the frontend draws (worn armour included), else the model
        // the module's descriptor of the entity names.
        self.body_appearance(entity)
            .map(|b| b.model)
            .or_else(|| {
                self.module_view()?
                    .entities
                    .iter()
                    .find(|d| d.id == entity)
                    .and_then(|d| d.model.clone())
            })
            .map(|m| m.trim().to_ascii_lowercase())
            .filter(|m| !m.is_empty())
    }

    /// The animations of stunt model `model` for the staged actor `entity`: the
    /// conversation's own read of it, else, when `model` is the actor's own
    /// body model (an entry that named none), the animations the world holds
    /// for the actor.
    fn stunt_animations_for(
        &self,
        d: &LoadedDialogue,
        entity: EntityId,
        model: &str,
    ) -> Option<Arc<ModelAnimations>> {
        if let Some(named) = d.stunt_animations.get(model) {
            return Some(Arc::clone(named));
        }
        if self.own_stunt_model(entity).as_deref() != Some(model) {
            return None;
        }
        self.script
            .as_deref()
            .and_then(|s| s.animations.get(&entity))
            .cloned()
    }

    // ---- read-only views --------------------------------------------------

    /// The dialogue state, when scripts are enabled.
    #[must_use]
    pub fn dialogue(&self) -> Option<&DialogueState> {
        self.script.as_deref().map(|s| &s.dialogue)
    }

    /// The module's conversations, when scripts are enabled.
    #[must_use]
    pub fn dialogue_library(&self) -> Option<&DialogueLibrary> {
        self.script.as_deref().map(|s| s.dialogues.as_ref())
    }

    /// Dialogue counters (not hashed).
    #[must_use]
    pub fn dialogue_stats(&self) -> Option<&super::DialogueStats> {
        self.script.as_deref().map(|s| &s.dialogue_stats)
    }

    /// Journal quest states by lowercase tag.
    #[must_use]
    pub fn journal(&self) -> Option<&std::collections::BTreeMap<String, i32>> {
        self.script.as_deref().map(|s| &s.journal)
    }

    /// The `ComputerType` of the conversation in progress (a row of
    /// `comptypes.2da`; 0 is the standard terminal), or `None` without one.
    /// Presentation only: it is not in the snapshot or the hash.
    #[must_use]
    pub fn dialogue_computer_type(&self) -> Option<u8> {
        let s = self.script.as_deref()?;
        let c = s.dialogue.active.as_ref()?;
        s.dialogues.get(&c.dialogue).map(|d| d.computer_type())
    }

    /// The view every snapshot carries while a conversation is in progress.
    #[must_use]
    pub fn dialogue_view(&self) -> Option<DialogueView> {
        let s = self.script.as_deref()?;
        let c = s.dialogue.active.as_ref()?;
        Some(DialogueView {
            conversation: c.id,
            kind: c.kind,
            owner: c.owner,
            speaker: c.speaker,
            listener: c.node_listener,
            node: c.node,
            entry: c.entry,
            text: c.text,
            voice_resref: s
                .dialogues
                .get(&c.dialogue)
                .and_then(|d| d.audio.get(c.entry as usize))
                .and_then(Option::as_ref)
                .map(|audio| audio.resref.clone()),
            lip_resrefs: s
                .dialogues
                .get(&c.dialogue)
                .map_or_else(Vec::new, |d| d.lip_candidates(c.entry as usize)),
            replies: c.reply_views(&s.dialogues, &s.dialogue.reply_records),
            phase: c.phase,
            paused: c.paused,
            skippable: c.skippable
                && !s
                    .dialogues
                    .get(&c.dialogue)
                    .is_some_and(|d| d.entry_unskippable(c.entry as usize))
                && !c.paused
                && matches!(c.phase, DialoguePhase::Speaking { .. }),
            staging: c.staging.as_ref().map(super::DialogueStaging::to_view),
            active_camera: c.active_camera.as_ref().map(super::ActiveCamera::to_view),
            hides_held_items: s
                .dialogues
                .get(&c.dialogue)
                .is_some_and(|d| d.unequips_held_items()),
            hides_head_gear: s
                .dialogues
                .get(&c.dialogue)
                .is_some_and(|d| d.unequips_head_gear()),
        })
    }

    /// Attaches the profile's talk table: the text-length rule reads entry
    /// lengths from it, and the dialogue text query resolves text with it.
    /// Attach it before the first step; runs compare equal only when both
    /// attach the same table.
    pub fn attach_talk_table(&mut self, talk: Arc<TalkTable>) {
        // (ADR-0018 amendment 48) This game's strings may hold writers' notes.
        let hide = self.game.traits().braces_hold_notes;
        self.talk = Some(if talk.notes_hidden() == hide {
            talk
        } else {
            Arc::new(Arc::unwrap_or_clone(talk).hiding_notes(hide))
        });
    }

    /// The attached talk table.
    #[must_use]
    pub fn talk_table(&self) -> Option<&TalkTable> {
        self.talk.as_deref()
    }

    /// Whether a script locked the head of `id` against following the
    /// speaker (`SetLockHeadFollowInDialog`). A read of stored state for the
    /// frontend's head turn; nothing in the simulation depends on it.
    #[must_use]
    pub fn head_follow_locked(&self, id: EntityId) -> bool {
        self.script
            .as_deref()
            .is_some_and(|s| s.dialogue.lock_head_follow.contains(&id))
    }

    /// Answers read-only queries (ADR-0016 decisions 2 and 4): never runs a
    /// script, draws a random number or changes a counter.
    #[must_use]
    pub fn query(&self, queries: &[Query]) -> Vec<QueryResult> {
        queries
            .iter()
            .map(|q| match q {
                Query::DialogueText => QueryResult::DialogueText(self.dialogue_text()),
                Query::Affordances { actor } => QueryResult::Affordances(self.affordances(*actor)),
                Query::Party => QueryResult::Party(self.party_view()),
                Query::PartySelection => QueryResult::PartySelection(self.party_selection_view()),
                Query::GalaxyMap => QueryResult::GalaxyMap(self.galaxy_map_view()),
                Query::UpgradeScreen => QueryResult::UpgradeScreen(self.upgrade_screen_view()),
                Query::SwoopUpgradeScreen => {
                    QueryResult::SwoopUpgradeScreen(self.swoop_upgrade_screen_view())
                }
                Query::CraftScreen => QueryResult::CraftScreen(self.craft_screen_view()),
                Query::UpgradeItem { item } => {
                    QueryResult::UpgradeItem(self.upgrade_item_view(*item))
                }
                Query::Pazaak => QueryResult::Pazaak(self.pazaak_view()),
                Query::MinigameScene => QueryResult::MinigameScene(self.minigame_scene_view()),
                Query::CombatStatus => QueryResult::CombatStatus(self.combat_status_view()),
                Query::AttackPreview {
                    actor,
                    target,
                    mode,
                } => QueryResult::AttackPreview(self.attack_preview(*actor, *target, *mode)),
                Query::Quickbar { actor } => QueryResult::Quickbar(self.quickbar_view(*actor)),
                Query::PowerArea { actor, power } => {
                    QueryResult::PowerArea(self.power_area(*actor, *power))
                }
                Query::AttackEffectiveness {
                    actor,
                    target,
                    attack,
                } => QueryResult::AttackEffectiveness(
                    self.attack_effectiveness(*actor, *target, *attack),
                ),
                Query::Inventory { owner } => QueryResult::Inventory(self.inventory_view(*owner)),
                Query::Equipment { owner } => QueryResult::Equipment(self.equipment_view(*owner)),
                Query::Powers { owner } => QueryResult::Powers(self.power_views(*owner)),
                Query::CharacterStatus { actor } => {
                    QueryResult::CharacterStatus(self.character_status_view(*actor))
                }
                Query::Journal => QueryResult::Journal(self.journal_entries_view()),
                Query::DefaultLevelUpChoices { actor } => {
                    QueryResult::DefaultLevelUpChoices(self.default_level_up_choices(*actor))
                }
                Query::ItemOptions { actor, item } => {
                    QueryResult::ItemOptions(self.item_options_view(*actor, *item))
                }
                Query::DialogueIdentity => {
                    QueryResult::DialogueIdentity(self.dialogue_identity_view())
                }
                Query::Store { store } => QueryResult::Store(self.store_view(*store)),
                Query::Credits => QueryResult::Credits(self.credits()),
                Query::LevelUpOptions { actor } => {
                    QueryResult::LevelUpOptions(self.level_up_options(*actor))
                }
                Query::CharacterSheet { actor } => {
                    QueryResult::CharacterSheet(self.character_sheet_view(*actor))
                }
                Query::JournalText => QueryResult::JournalText(self.journal_text_view()),
                _ => QueryResult::DialogueText(None),
            })
            .collect()
    }

    fn dialogue_text(&self) -> Option<DialogueTextView> {
        let s = self.script.as_deref()?;
        let c = s.dialogue.active.as_ref()?;
        let d = s.dialogues.get(&c.dialogue)?;
        let talk = self.talk.as_deref();
        // (ADR-0044) The player's name for its tokens.
        let name = self
            .player()
            .and_then(|p| self.sheet(p))
            .and_then(|s| s.name.as_ref());
        let entry = d
            .entry(c.entry as usize)
            .and_then(|n| resolve(talk, n.text.as_ref(), &c.tokens, name));
        let replies = c
            .offered
            .iter()
            .map(|r| {
                d.reply(*r as usize)
                    .and_then(|n| resolve(talk, n.text.as_ref(), &c.tokens, name))
            })
            .collect();
        Some(DialogueTextView {
            node: c.node,
            entry,
            replies,
        })
    }

    /// Installs a saved dialogue state (the load half of ADR-0018 decision
    /// 1). A conversation whose resource is no longer loaded, or whose
    /// digest differs, is aborted at once (`ContentChanged`; no script runs);
    /// transient fields are cleared. Returns the events of the restore (a
    /// load is not a step: the caller appends them to the event stream).
    pub fn restore_dialogue(&mut self, mut state: DialogueState) -> Vec<CoreEvent> {
        let tick = self.tick();
        let mut events = Vec::new();
        let Some(s) = self.script.as_deref_mut() else {
            return events;
        };
        state.pending = None;
        state.hook = None;
        if let Some(c) = state.active.as_mut() {
            c.input = None;
        }
        let changed = state.active.as_ref().and_then(|c| {
            let same = s
                .dialogues
                .get(&c.dialogue)
                .is_some_and(|d| d.digest == c.digest);
            (!same).then_some(c.id)
        });
        if let Some(id) = changed {
            state.active = None;
            bump(
                &mut s.dialogue_stats.ended,
                end_reason_name(DialogueEndReason::ContentChanged),
            );
            events.push(CoreEvent::DialogueEnded {
                tick,
                conversation: id,
                reason: DialogueEndReason::ContentChanged,
            });
        }
        let context = state.active.as_ref().and_then(|c| {
            (c.kind != DialogueKind::Bark).then_some(PlayContext::Conversation {
                owner: c.owner,
                speaker: c.speaker,
            })
        });
        s.dialogue = state;
        match context {
            Some(ctx) => {
                self.control.set_context(ctx);
                self.control.set_camera(CameraOwner::Content);
            }
            None => {
                self.control.set_context(PlayContext::World);
                self.control.set_camera(CameraOwner::Player);
            }
        }
        events
    }

    // ---- phase 1: dialogue commands --------------------------------------

    /// Validates a dialogue command after the actor checks (exists, party,
    /// leader). Changes nothing.
    pub(crate) fn validate_dialogue(
        &self,
        body: &CoreCommand,
    ) -> Result<DialogueInput, RejectReason> {
        let active = self
            .script
            .as_deref()
            .and_then(|s| s.dialogue.active.as_ref());
        let Some(c) = active else {
            return Err(RejectReason::NoConversation);
        };
        self.control.check_class(body.class())?;
        match body {
            CoreCommand::AbortConversation { .. } => Ok(DialogueInput::Abort),
            CoreCommand::SkipNode { node, .. } => {
                if *node != c.node {
                    return Err(RejectReason::StaleNode);
                }
                if c.paused {
                    return Err(RejectReason::DialoguePaused);
                }
                // (provisional) A line marked `NodeUnskippable`
                // is as an unskippable conversation's.
                let line_unskippable = self
                    .script
                    .as_deref()
                    .and_then(|s| s.dialogues.get(&c.dialogue))
                    .is_some_and(|d| d.entry_unskippable(c.entry as usize));
                let skippable = c.skippable && !line_unskippable;
                if !(skippable || self.settings.skip_policy == super::SkipPolicy::All)
                    || !matches!(c.phase, DialoguePhase::Speaking { .. })
                {
                    return Err(RejectReason::NotSkippable);
                }
                Ok(DialogueInput::Skip)
            }
            CoreCommand::SelectReply { node, reply, .. } => {
                if *node != c.node {
                    return Err(RejectReason::StaleNode);
                }
                if c.phase != DialoguePhase::AwaitingReply {
                    return Err(RejectReason::NotAwaitingReply);
                }
                if c.paused {
                    return Err(RejectReason::DialoguePaused);
                }
                if (*reply as usize) >= c.offered.len() {
                    return Err(RejectReason::NoSuchReply);
                }
                Ok(DialogueInput::Reply(*reply))
            }
            _ => Err(RejectReason::UnsupportedCommand),
        }
    }

    /// Stores an accepted dialogue command for this tick's dialogue phase.
    pub(crate) fn apply_dialogue_input(&mut self, input: DialogueInput) {
        if let Some(c) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.dialogue.active.as_mut())
        {
            c.input = Some(input);
        }
    }

    // ---- requests -----------------------------------------------------------

    fn refuse(&mut self, dialogue: &str, caller: ScriptObject, reason: DialogueRefusal) {
        let tick = self.tick();
        if let Some(s) = self.script.as_deref_mut() {
            bump(&mut s.dialogue_stats.refused, refusal_name(reason));
        }
        self.out.push(CoreEvent::DialogueStartRefused {
            tick,
            dialogue: dialogue.to_owned(),
            caller,
            reason,
        });
    }

    pub(crate) fn busy(&self) -> bool {
        self.script
            .as_deref()
            .is_some_and(|s| s.dialogue.active.is_some() || s.dialogue.pending.is_some())
    }

    /// Whether `object` owns the active conversation and that conversation is
    /// paused (ADR-0018 amendment 15).
    pub(crate) fn owns_paused_conversation(&self, object: ScriptObject) -> bool {
        self.active().is_some_and(|c| c.paused && c.owner == object)
    }

    /// Whether a scripted conversation start, about to join a queue, adds
    /// nothing instead (ADR-0018 amendment 44), and counts why:
    /// * the first party slot is filled and every member of the first three
    ///   slots that has a sheet has no hit points left, conversation or not
    ///   (`GameTraits::start_needs_a_living_party`);
    /// * a delayed script (a `DelayCommand` run, or what it runs) makes it
    ///   while a conversation that is not a bark runs: the start is judged
    ///   when the delayed script runs, not when it was delayed
    ///   (`GameTraits::delayed_start_dropped_while_talking`).
    pub(crate) fn start_adds_nothing(&mut self) -> bool {
        let traits = self.game.traits();
        let party_down = traits.start_needs_a_living_party && {
            let sheets: Vec<i32> = (0..3)
                .filter_map(|i| self.party_member_by_index(i))
                .filter_map(|m| self.sheet(m).map(|s| s.hit_points))
                .collect();
            self.party_member_by_index(0).is_some()
                && !sheets.is_empty()
                && sheets.iter().all(|hp| *hp <= 0)
        };
        let delayed = !party_down
            && traits.delayed_start_dropped_while_talking
            && self.active().is_some_and(|c| c.kind != DialogueKind::Bark)
            && self
                .script
                .as_deref()
                .is_some_and(|s| s.frames.iter().any(|f| f.source == ScriptSource::Delay));
        let key = if party_down {
            "party_down"
        } else if delayed {
            "delayed_while_talking"
        } else {
            return false;
        };
        self.count_start_gate(key);
        true
    }

    /// Counts what a gate of a scripted start did (`DialogueStats::start_gates`).
    pub(crate) fn count_start_gate(&mut self, key: &str) {
        if let Some(s) = self.script.as_deref_mut() {
            bump(&mut s.dialogue_stats.start_gates, key);
        }
    }

    /// Every creature of the area that is not in the party and is hostile to
    /// its leader loses its queued actions and the attack it is making, at
    /// every tick of a conversation that is not a bark, paused or not (ADR-0018
    /// amendment 46). Who takes part in the conversation, and how far off a
    /// creature stands, make no difference.
    fn hostiles_stand_down(&mut self) {
        let Some(leader) = self.control.leader() else {
            return;
        };
        let hostile: Vec<EntityId> = self
            .entities
            .iter()
            .filter(|(id, e)| {
                e.kind == EntityKind::Creature
                    && !self.control.in_party(**id)
                    && self
                        .reputation_of(**id, leader)
                        .is_some_and(|r| r <= crate::faction::HOSTILE_MAX)
            })
            .map(|(id, _)| *id)
            .collect();
        for id in hostile {
            let removed = self.strip_for_conversation(ScriptObject::Entity(id));
            if removed > 0
                && let Some(s) = self.script.as_deref_mut()
            {
                *s.dialogue_stats
                    .start_gates
                    .entry("stripped".to_owned())
                    .or_insert(0) += u64::try_from(removed).unwrap_or(u64::MAX);
            }
        }
    }

    /// Whether `caller` is a placed object that cannot converse itself (a
    /// trigger, waypoint, sound, encounter, store or camera): its
    /// `ActionStartConversation` has the player converse (ADR-0018
    /// amendment 3).
    fn is_non_conversing_object(&self, caller: ScriptObject) -> bool {
        match caller {
            ScriptObject::Entity(id) => self.entities.get(&id).is_some_and(|e| {
                matches!(
                    e.kind,
                    EntityKind::Waypoint
                        | EntityKind::Trigger
                        | EntityKind::Sound
                        | EntityKind::Encounter
                        | EntityKind::Store
                        | EntityKind::Camera
                )
            }),
            _ => false,
        }
    }

    /// Whether a scripted start by `caller` made while a conversation runs
    /// or is pending is dropped (refused `Busy`) instead of waiting
    /// (ADR-0018 amendment 18). A non-conversing object's start is
    /// dropped: the companion banter trigger queues one start for every
    /// banter that qualifies and relies on only the first one playing
    /// (KotOR.js `ActionDialogObject` fails a
    /// start while in dialogue). The owner of a paused conversation does not
    /// wait either (amendment 15). Every other start waits.
    pub(crate) fn drops_start_while_busy(&self, caller: ScriptObject) -> bool {
        self.owns_paused_conversation(caller) || self.is_non_conversing_object(caller)
    }

    /// Whether `caller` owns the conversation in progress, asks for the same
    /// one again (`dialogue`, or its own when empty) and the line showing is
    /// not the last: such a start is dropped (refused `Busy`) instead of
    /// waiting (ADR-0018 amendment 36, provisional). KotOR II
    /// stages a scene from a script that its first line runs and that itself
    /// starts the scene; if that start waited, the scene would begin again
    /// each time it ended, for ever. A start from the last line, which is how
    /// content goes back to the top of a menu, waits as any other. A bark the
    /// caller owns is never queued behind itself, on any line (amendment 38):
    /// an object that barks each time it is struck held
    /// its own queue shut with the barks still to come.
    pub(crate) fn asks_for_the_running_conversation(
        &self,
        caller: ScriptObject,
        dialogue: &str,
    ) -> bool {
        let Some(c) = self.active().filter(|c| c.owner == caller) else {
            return false;
        };
        let same = if dialogue.is_empty() {
            self.own_conversation(caller)
                .is_some_and(|own| own == c.dialogue)
        } else {
            dialogue == c.dialogue
        };
        if c.kind == DialogueKind::Bark {
            return same;
        }
        same && self.loaded(&c.dialogue).is_some_and(|d| {
            d.entry_links(c.entry as usize)
                .iter()
                .filter_map(|l| l.index)
                .any(|r| !d.reply_links(r as usize).is_empty())
        })
    }

    /// Whether a bark in progress gives way to a request for `dialogue`:
    /// the bark is the only conversation running (no start is pending) and
    /// `dialogue` is not itself a bark. A bark leaves the player's control
    /// and the camera alone, so it must not refuse the terminal or
    /// the talk a player starts in a fight (`specs/dialogue.md`).
    fn bark_yields_to(&self, dialogue: &str, by_player: bool) -> bool {
        let bark_running = self
            .script
            .as_deref()
            .is_some_and(|s| s.dialogue.pending.is_none())
            && self.active().is_some_and(|c| c.kind == DialogueKind::Bark);
        // A player who clicks another speaker while a bark plays cuts it off, even
        // for another bark; a script's bark never cuts one.
        bark_running
            && (by_player
                || self
                    .loaded(dialogue)
                    .is_some_and(|d| !starts_as_bark(&d, self.talk.as_deref())))
    }

    /// Whether a request comes from the player's own click on a speaker: the
    /// player's talk action, or the conversation that a click-started dialogue
    /// hook begins.
    fn is_player_initiated(&self, source: DialogueStartSource) -> bool {
        match source {
            DialogueStartSource::Action { caller } => {
                self.player().map(ScriptObject::Entity) == Some(caller)
            }
            DialogueStartSource::Begin { in_dialog_hook, .. } => {
                in_dialog_hook
                    && self
                        .script
                        .as_deref()
                        .and_then(|s| s.dialogue.hook.as_ref())
                        .is_some_and(|h| h.by_player)
            }
            _ => false,
        }
    }

    pub(super) fn own_conversation(&self, object: ScriptObject) -> Option<String> {
        self.script
            .as_deref()?
            .obj(object)?
            .conversation
            .clone()
            .filter(|c| !c.is_empty())
    }

    fn caller_of(source: DialogueStartSource) -> ScriptObject {
        match source {
            DialogueStartSource::Action { caller } | DialogueStartSource::Begin { caller, .. } => {
                caller
            }
            _ => ScriptObject::Module,
        }
    }

    /// Queues a start for this tick's dialogue phase, or refuses it.
    fn request_conversation(
        &mut self,
        dialogue: String,
        owner: ScriptObject,
        listener: Option<EntityId>,
        source: DialogueStartSource,
    ) -> bool {
        let caller = Self::caller_of(source);
        if self.busy() && !self.bark_yields_to(&dialogue, self.is_player_initiated(source)) {
            self.refuse(&dialogue, caller, DialogueRefusal::Busy);
            return false;
        }
        let loaded = self
            .script
            .as_deref()
            .is_some_and(|s| s.dialogues.get(&dialogue).is_some());
        if dialogue.is_empty() || !loaded {
            self.refuse(&dialogue, caller, DialogueRefusal::Missing);
            return false;
        }
        if !self.object_exists(owner) || listener.is_some_and(|l| !self.contains(l)) {
            self.refuse(&dialogue, caller, DialogueRefusal::NoParticipant);
            return false;
        }
        // A player's click on another speaker cuts a bark short at once, so the
        // bark's voice-over stops with its end event; the tick's dialogue
        // phase cuts a bark that a non-bark replaces.
        if self.is_player_initiated(source)
            && self.active().is_some_and(|c| c.kind == DialogueKind::Bark)
            && self
                .loaded(&dialogue)
                .is_some_and(|d| starts_as_bark(&d, self.talk.as_deref()))
        {
            self.end_conversation(DialogueEndReason::Finished);
        }
        if let Some(s) = self.script.as_deref_mut() {
            s.dialogue.pending = Some(StartRequest {
                dialogue,
                owner,
                listener,
                source,
            });
        }
        true
    }

    /// The object that converses when `caller` runs `ActionStartConversation`
    /// (ADR-0018 amendment 3). A trigger, waypoint, sound, encounter, store
    /// or camera cannot take part in a conversation, and neither can the
    /// module or the area: a script of one of them that starts a conversation
    /// with a target has the **player** do it (KotOR.js
    /// `ModuleTrigger.actionDialogObject`). Every other caller converses
    /// itself.
    pub(super) fn conversant_for(&self, caller: ScriptObject) -> ScriptObject {
        let cannot = match caller {
            ScriptObject::Entity(_) => self.is_non_conversing_object(caller),
            _ => true,
        };
        match self.player() {
            Some(p) if cannot => ScriptObject::Entity(p),
            _ => caller,
        }
    }

    /// `ActionStartConversation` at the front of `caller`'s queue (ADR-0018
    /// decision 3). When the target is a non-player creature with a loaded
    /// dialogue hook, the hook fires (with `caller` as the speaker) and its
    /// `BeginConversation` starts the conversation (KotOR.js
    /// `ActionDialogObject`). Otherwise the conversation starts at once
    /// between the non-player participant (the owner) and the other.
    /// `scene`: an entry script started it.
    pub(crate) fn action_start_conversation(
        &mut self,
        caller: ScriptObject,
        target: Option<ScriptObject>,
        dialogue: &str,
        use_leader: bool,
        scene: bool,
    ) {
        // The main character takes the place of a companion that leads
        // (ADR-0027 amendment 33).
        let roles = (scene && !self.busy())
            .then(|| self.scene_roles(caller, target, dialogue))
            .flatten();
        let Some(roles) = roles else {
            self.start_conversation_with(caller, target, dialogue, use_leader, false);
            return;
        };
        self.start_conversation_with(roles.caller, Some(roles.target), dialogue, false, false);
        if self.busy() {
            self.main_character_leads_scene(&roles);
        }
    }

    /// A player's click that talks to `target` (ADR-0047 amendment 2). As
    /// `ActionStartConversation`, except that a fight does not stop it: a
    /// bark gives way before the target's hook runs, and the hook does not
    /// see who last attacked the speaker (the generic `OnDialog` declines a
    /// speaker with a living attacker in view).
    pub(crate) fn player_talk(&mut self, actor: EntityId, target: EntityId) {
        self.start_conversation_with(
            ScriptObject::Entity(actor),
            Some(ScriptObject::Entity(target)),
            "",
            false,
            true,
        );
    }

    /// Whether `who` is the speaker of a dialogue hook a player's click is
    /// running now (`GetLastHostileActor` answers no one for it).
    #[must_use]
    pub(crate) fn is_player_talk_speaker(&self, who: EntityId) -> bool {
        self.script
            .as_deref()
            .and_then(|s| s.dialogue.hook.as_ref())
            .is_some_and(|h| h.by_player && h.speaker == ScriptObject::Entity(who))
    }

    fn start_conversation_with(
        &mut self,
        caller: ScriptObject,
        target: Option<ScriptObject>,
        dialogue: &str,
        use_leader: bool,
        by_player: bool,
    ) {
        let caller = self.conversant_for(caller);
        let source = DialogueStartSource::Action { caller };
        let Some(target) = target.filter(|t| self.object_exists(*t)) else {
            self.refuse(dialogue, caller, DialogueRefusal::NoParticipant);
            return;
        };
        let player = self.player().map(ScriptObject::Entity);
        let has_hook = |w: &World, o: ScriptObject| {
            w.script
                .as_deref()
                .and_then(|s| s.obj(o))
                .is_some_and(|x| x.hooks.contains_key(&ScriptHook::Dialogue))
        };
        let target_is_creature = matches!(target, ScriptObject::Entity(id)
            if self.entities.get(&id).is_some_and(|e| e.kind == EntityKind::Creature));
        // The hook is a creature's way of being addressed by a creature: a
        // placeable or door that starts a conversation (a terminal's script
        // addresses the leader, `GetPartyMemberByIndex(0)`) converses itself
        // (KotOR.js `ActionDialogObject`: only a creature caller fires the
        // target's `OnDialog`; reone has no hook at all).
        let caller_is_creature = matches!(caller, ScriptObject::Entity(id)
            if self.entities.get(&id).is_some_and(|e| matches!(e.kind, EntityKind::Creature | EntityKind::Player)));
        // The addressed creature's hook fires whatever the resref (empty or
        // named) and whoever the caller is (ADR-0018 amendment 32,
        // which supersedes amendment 31's exception): its
        // `OBJECT_SELF` is the target. Who owns the conversation its
        // `BeginConversation` opens is `begin_roles`.
        if caller_is_creature && target != caller && target_is_creature && has_hook(self, target) {
            // The conversation the hook is expected to open, for the busy and
            // bark check: the hook's own `BeginConversation()` rule with the
            // caller as the object that addressed it.
            let wanted = if dialogue.is_empty() {
                let speaker = match caller {
                    ScriptObject::Entity(id) => Some(id),
                    _ => None,
                };
                let owner = self.begin_roles(target, speaker).0;
                self.own_conversation(owner).unwrap_or_default()
            } else {
                dialogue.to_owned()
            };
            if self.busy() && !(by_player && self.bark_yields_to(&wanted, true)) {
                self.refuse(dialogue, caller, DialogueRefusal::Busy);
                return;
            }
            if let Some(s) = self.script.as_deref_mut() {
                s.dialogue.hook = Some(DialogHook {
                    owner: target,
                    speaker: caller,
                    dialogue: dialogue.to_owned(),
                    by_player,
                });
            }
            self.fire_hook(
                target,
                ScriptHook::Dialogue,
                EventData {
                    speaker: Some(caller),
                    ..EventData::default()
                },
            );
            if let Some(s) = self.script.as_deref_mut() {
                s.dialogue.hook = None;
            }
            return;
        }
        // The owner is the participant that is not the player (reone,
        // KotOR.js `startConversation`).
        let (owner, listener) = if Some(caller) == player {
            (target, caller)
        } else {
            (caller, target)
        };
        let mut listener = match listener {
            ScriptObject::Entity(id) => Some(id),
            _ => None,
        };
        if use_leader && listener.is_some_and(|l| self.control.in_party(l)) {
            listener = self.control.leader();
        }
        let name = if dialogue.is_empty() {
            self.own_conversation(owner).unwrap_or_default()
        } else {
            dialogue.to_owned()
        };
        self.request_conversation(name, owner, listener, source);
    }

    /// Who owns the conversation a `BeginConversation` from `caller` opens,
    /// and who listens (ADR-0018 amendment 32). `other` is
    /// the object the call names, else the one that addressed the running
    /// hook, else the player. With the player as `other` the caller owns it;
    /// else a caller that is the player or a party member hands ownership to
    /// `other`; else the caller owns it.
    fn begin_roles(
        &self,
        caller: ScriptObject,
        other: Option<EntityId>,
    ) -> (ScriptObject, Option<EntityId>) {
        let Some(other) = other else {
            return (caller, None);
        };
        let caller_entity = match caller {
            ScriptObject::Entity(id) => Some(id),
            _ => None,
        };
        let caller_is_ours =
            caller_entity.is_some_and(|c| Some(c) == self.player() || self.control.in_party(c));
        if Some(other) == self.player() || !caller_is_ours {
            (caller, Some(other))
        } else {
            (ScriptObject::Entity(other), caller_entity)
        }
    }

    /// `BeginConversation(sResRef, oObjectToDialog)` with `caller` as
    /// `OBJECT_SELF`. `begin_roles` picks the owner and the listener. The
    /// resref is `dialogue` if set, else the one the addressing action named,
    /// else the owner's own.
    pub(crate) fn begin_conversation(
        &mut self,
        caller: ScriptObject,
        dialogue: &str,
        target: Option<ScriptObject>,
    ) -> bool {
        // It answers someone who addressed the caller. At the end of a
        // conversation nobody does: the same script on both hooks would open
        // it again for good (ADR-0018 amendment 40).
        if self
            .script
            .as_deref()
            .is_some_and(|s| s.dialogue.ending == Some(caller))
        {
            return false;
        }
        let hook = self
            .script
            .as_deref()
            .and_then(|s| s.dialogue.hook.clone())
            .filter(|h| h.owner == caller);
        let entity = |o: Option<ScriptObject>| match o {
            Some(ScriptObject::Entity(id)) => Some(id),
            _ => None,
        };
        let other = entity(target)
            .or_else(|| entity(hook.as_ref().map(|h| h.speaker)))
            .or_else(|| self.player());
        let (owner, listener) = self.begin_roles(caller, other);
        let name = if !dialogue.is_empty() {
            dialogue.to_owned()
        } else if let Some(h) = hook.as_ref().filter(|h| !h.dialogue.is_empty()) {
            h.dialogue.clone()
        } else {
            self.own_conversation(owner).unwrap_or_default()
        };
        let source = DialogueStartSource::Begin {
            caller,
            in_dialog_hook: hook.is_some(),
        };
        self.request_conversation(name, owner, listener, source)
    }

    /// `ActionPauseConversation` (`true`) / `ActionResumeConversation`
    /// (`false`) at the front of a queue.
    pub fn pause_conversation(&mut self, paused: bool) {
        let tick = self.tick();
        let Some(s) = self.script.as_deref_mut() else {
            return;
        };
        let Some(c) = s.dialogue.active.as_mut() else {
            s.dialogue_stats.pause_without_conversation += 1;
            return;
        };
        if c.paused != paused {
            c.paused = paused;
            if let Some(cam) = c.active_camera.as_mut() {
                cam.paused = paused;
            }
            if let Some(st) = c.staging.as_mut() {
                for a in &mut st.actors {
                    a.paused = paused;
                }
            }
            let conversation = c.id;
            self.out.push(CoreEvent::DialoguePauseChanged {
                tick,
                conversation,
                paused,
            });
        }
    }

    /// `SetDialogPlaceableCamera(nCameraId)`: a camera directive for the
    /// conversation in progress.
    pub(crate) fn dialog_placeable_camera(&mut self, camera_id: i32) {
        let tick = self.tick();
        let Some(s) = self.script.as_deref_mut() else {
            return;
        };
        let Some(c) = s.dialogue.active.as_ref() else {
            s.dialogue_stats.camera_without_conversation += 1;
            return;
        };
        let shot = CameraShot {
            angle: PLACEABLE_CAMERA_ANGLE,
            camera_id: Some(camera_id),
            static_camera: s.dialogues.camera(camera_id),
            animation: None,
            model: None,
            field_of_view_millideg: None,
            video_effect: None,
            camera_height_offset_mm: None,
            target_height_offset_mm: None,
            cycled_angle: None,
            old_hit_check: false,
            speaker_pullback_mm: None,
            listener_pullback_mm: None,
            reply_wait: false,
        };
        let conversation = c.id;
        let node = c.node;
        let paused = c.paused;
        self.out.push(CoreEvent::DialogueCamera {
            tick,
            conversation,
            shot: shot.clone(),
        });
        if let Some(c) = s.dialogue.active.as_mut() {
            c.active_camera = Some(super::ActiveCamera {
                conversation,
                node,
                shot,
                start_tick: tick,
                elapsed_playback_ticks: 0,
                paused,
            });
        }
    }

    /// Clears actor staging and active camera directive on module departure.
    pub fn cleanup_dialogue_staging(&mut self) {
        if let Some(s) = self.script.as_deref_mut()
            && let Some(c) = s.dialogue.active.as_mut()
        {
            c.staging = None;
            c.active_camera = None;
        }
    }

    /// Whether `object` takes part in the conversation in progress (owner,
    /// listener or current speaker).
    pub(crate) fn in_conversation(&self, object: ScriptObject) -> bool {
        let Some(c) = self
            .script
            .as_deref()
            .and_then(|s| s.dialogue.active.as_ref())
        else {
            return false;
        };
        let entity = match object {
            ScriptObject::Entity(id) => Some(id),
            _ => None,
        };
        c.owner == object || (entity.is_some() && (c.listener == entity || c.speaker == entity))
    }

    /// The object the running script's caller is talking with
    /// (`GetLastSpeaker`): the object that addressed the running dialogue
    /// hook, else the other party of the conversation in progress.
    pub(crate) fn last_speaker(&self, caller: Option<ScriptObject>) -> Option<ScriptObject> {
        let s = self.script.as_deref()?;
        if let Some(sp) = s.current_data().speaker {
            return Some(sp);
        }
        let c = s.dialogue.active.as_ref()?;
        if caller == Some(c.owner) {
            c.listener.map(ScriptObject::Entity)
        } else {
            Some(c.owner)
        }
    }

    /// `AddJournalQuestEntry(tag, state, bAllowOverrideHigher)`: sets the
    /// quest's state unless it would lower it without the override.
    pub(crate) fn add_journal_entry(
        &mut self,
        tag: &str,
        state: i32,
        allow_lower: bool,
        source: JournalSource,
    ) {
        let tick = self.tick();
        let quest = tag.trim().to_ascii_lowercase();
        if quest.is_empty() {
            return;
        }
        let Some(s) = self.script.as_deref_mut() else {
            return;
        };
        let previous = s.journal.get(&quest).copied();
        if previous == Some(state) || previous.is_some_and(|p| state < p && !allow_lower) {
            return;
        }
        s.journal.insert(quest.clone(), state);
        self.out.push(CoreEvent::JournalUpdated {
            tick,
            quest: quest.clone(),
            state,
            previous,
            source,
        });
        self.journal_entry_xp(&quest, state);
    }

    /// The experience of a journal entry just reached (ADR-0018 amendment 10):
    /// the entry's `XP_Percentage` times the `plot.2da` row of its category's
    /// `PlotIndex`, rounded to the nearest whole point, through
    /// `award_plot_experience` (every companion gets its share).
    /// A quest without a row or
    /// an entry without a share pays nothing. Paid on each change of state to
    /// the entry (provisional).
    fn journal_entry_xp(&mut self, quest: &str, state: i32) {
        let Some(defs) = self.journal_defs.clone() else {
            return;
        };
        let Some(q) = defs.quests.get(quest) else {
            return;
        };
        let (Some(index), Some(share)) = (
            q.plot_index.filter(|p| *p >= 0),
            u32::try_from(state)
                .ok()
                .and_then(|id| q.xp_shares.get(&id)),
        ) else {
            return;
        };
        let Some(xp) = self.objects.plot.xp_at(index) else {
            return;
        };
        let fraction = f64::from(f32::from_bits(*share));
        #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
        let amount = ((xp as f64) * fraction)
            .round()
            .clamp(0.0, f64::from(i32::MAX)) as i32;
        if amount == 0 {
            return;
        }
        if self.award_plot_experience(amount)
            && let Some(s) = self.script.as_deref_mut()
        {
            s.dialogue_stats.journal_xp_paid += i64::from(amount);
        }
    }

    /// `RemoveJournalQuestEntry(tag)`.
    pub(crate) fn remove_journal_entry(&mut self, tag: &str) {
        let tick = self.tick();
        let quest = tag.trim().to_ascii_lowercase();
        let Some(s) = self.script.as_deref_mut() else {
            return;
        };
        if let Some(previous) = s.journal.remove(&quest) {
            self.out.push(CoreEvent::JournalUpdated {
                tick,
                quest,
                state: 0,
                previous: Some(previous),
                source: JournalSource::Script,
            });
        }
    }

    // ---- phase 6 --------------------------------------------------------------

    fn active(&self) -> Option<&Conversation> {
        self.script.as_deref()?.dialogue.active.as_ref()
    }

    /// Whether `id` is a staged actor of the conversation in progress
    /// (ADR-0033): its clips are authored for the scene.
    pub(crate) fn is_staged_actor(&self, id: EntityId) -> bool {
        self.active()
            .and_then(|c| c.staging.as_ref())
            .is_some_and(|st| st.is_staged(id))
    }

    /// The staged actors of the conversation in progress.
    pub(crate) fn staged_actors(&self) -> Vec<EntityId> {
        self.active()
            .and_then(|c| c.staging.as_ref())
            .map(|st| st.actors.iter().map(|a| a.entity).collect())
            .unwrap_or_default()
    }

    fn active_mut(&mut self) -> Option<&mut Conversation> {
        self.script.as_deref_mut()?.dialogue.active.as_mut()
    }

    pub(super) fn loaded(&self, name: &str) -> Option<Arc<LoadedDialogue>> {
        self.script.as_deref()?.dialogues.get(name).cloned()
    }

    /// Whether the current line has `WaitFlags` value 8 and a screen fade is
    /// still changing: the line then does not end.
    /// Any fade counts, the line's own or a
    /// script's, as the original asks its one fade panel. A skip still ends
    /// the line.
    fn line_waits_for_fade(&self, c: &Conversation) -> bool {
        let flagged = self
            .loaded(&c.dialogue)
            .and_then(|d| d.entry(c.entry as usize).and_then(|n| n.wait_flags))
            .is_some_and(|w| w & super::cameras::WAIT_FADE != 0);
        flagged && self.presentation.fade_running(self.tick().0)
    }

    /// Phase 6 of the tick (see the module docs).
    pub(crate) fn dialogue_phase(&mut self) {
        if self.script.is_none() {
            return;
        }
        if self.active().is_some_and(|c| c.kind != DialogueKind::Bark) {
            self.hostiles_stand_down();
        }
        if let Some(c) = self.active().cloned() {
            let owner_gone =
                !self.object_exists(c.owner) || c.listener.is_some_and(|l| !self.contains(l));
            if let Some(a) = self.active_mut() {
                a.input = None;
            }
            if owner_gone {
                self.end_conversation(DialogueEndReason::OwnerGone);
            } else {
                // ADR-0018 amendment 2: a skip or reply was accepted in
                // phase 1, before the action phase; if a script paused the
                // conversation in between, the pause wins and the input is
                // dropped (counted), exactly as if it had been refused
                // `DialoguePaused`. An abort is not blocked by a pause.
                let input = match c.input {
                    Some(DialogueInput::Skip | DialogueInput::Reply(_)) if c.paused => {
                        if let Some(s) = self.script.as_deref_mut() {
                            s.dialogue_stats.inputs_dropped_paused += 1;
                        }
                        None
                    }
                    other => other,
                };
                match input {
                    Some(DialogueInput::Abort) => {
                        self.end_conversation(DialogueEndReason::PlayerAbort);
                    }
                    Some(DialogueInput::Reply(i)) => self.take_reply(i, false),
                    Some(DialogueInput::Skip) => {
                        if let Some(s) = self.script.as_deref_mut() {
                            s.dialogue_stats.skips += 1;
                        }
                        self.out.push(CoreEvent::DialogueNodeSkipped {
                            tick: self.tick(),
                            conversation: c.id,
                            node: c.node,
                        });
                        self.line_ended();
                    }
                    None => {
                        // A script's pause holds the line, not what plays
                        // under it: the voice (ADR-0018 amendment 16), the
                        // camera's flight and the actors' clips (amendment
                        // 53). The line goes on counting and ends at the
                        // first unpaused tick once its time is out.
                        if let Some(a) = self.active_mut() {
                            if let Some(st) = a.staging.as_mut() {
                                st.step();
                            }
                            if let Some(cam) = a.active_camera.as_mut() {
                                cam.step();
                            }
                        }
                        if let DialoguePhase::Speaking { ticks_left } = c.phase {
                            let left = ticks_left.saturating_sub(1);
                            if left == 0 && !c.paused && self.line_waits_for_fade(&c) {
                                // Held a tick at a
                                // time until the fade has finished.
                                if let Some(s) = self.script.as_deref_mut() {
                                    bump(&mut s.dialogue_stats.timing, "fade_wait_tick");
                                }
                            } else if left == 0 && !c.paused {
                                self.line_ended();
                            } else if let Some(a) = self.active_mut() {
                                a.phase = DialoguePhase::Speaking { ticks_left: left };
                            }
                        }
                    }
                }
            }
        }
        let pending = self
            .script
            .as_deref_mut()
            .and_then(|s| s.dialogue.pending.take());
        if let Some(req) = pending {
            // A modal screen (the party selection, v11) is as busy as a
            // conversation in progress.
            if self.active().is_some_and(|c| c.kind == DialogueKind::Bark)
                && self
                    .loaded(&req.dialogue)
                    .is_some_and(|d| !starts_as_bark(&d, self.talk.as_deref()))
            {
                // A bark gives way (`bark_yields_to`); it ends as one does.
                self.end_conversation(DialogueEndReason::Finished);
            }
            if self.active().is_some() || self.control.screen_open() {
                let caller = Self::caller_of(req.source);
                self.refuse(&req.dialogue, caller, DialogueRefusal::Busy);
            } else {
                self.start_conversation(req);
            }
        }
        self.settle_carried_facing();
    }

    fn start_conversation(&mut self, req: StartRequest) {
        let tick = self.tick();
        let Some(d) = self.loaded(&req.dialogue) else {
            let caller = Self::caller_of(req.source);
            self.refuse(&req.dialogue, caller, DialogueRefusal::Missing);
            return;
        };
        // The kind until the starting entry is chosen: a bark when every
        // starting link leads to a bark-shaped entry. The entry chosen below
        // settles it (ADR-0018 amendment 20).
        let provisional = if starts_as_bark(&d, self.talk.as_deref()) {
            DialogueKind::Bark
        } else {
            d.kind_at(usize::MAX, self.talk.as_deref())
        };
        let mut stunt_sources_missing = 0u64;
        let mut stunt_retarget_missing = 0u64;
        let mut stunt_duplicate_bindings = 0u64;
        let mut bound_actors = Vec::new();
        if d.stages_actors() {
            for stunt in &d.dlg.stunts {
                let resolved = self.resolve_participant_entity(
                    stunt.participant.as_deref(),
                    req.owner,
                    req.listener,
                );
                let Some(entity) = resolved else {
                    stunt_retarget_missing += 1;
                    continue;
                };
                // An entry that names no stunt model (`m12aa_c06`'s hologram
                // of the admiral) is staged with the participant's own model
                // and its own clips (ADR-0033 amendment 3): left unstaged, its
                // area-space clips played as ordinary ones and carried the
                // body far from the shot.
                let stunt_model = stunt
                    .stunt_model
                    .as_ref()
                    .map(|r| r.as_str().trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty())
                    .or_else(|| self.own_stunt_model(entity));
                let Some(stunt_model) = stunt_model else {
                    stunt_sources_missing += 1;
                    continue;
                };
                if self
                    .stunt_animations_for(&d, entity, &stunt_model)
                    .is_none()
                {
                    stunt_sources_missing += 1;
                    continue;
                }
                if bound_actors
                    .iter()
                    .any(|a: &super::StagedActor| a.entity == entity)
                {
                    stunt_duplicate_bindings += 1;
                    continue;
                }
                bound_actors.push(super::StagedActor {
                    entity,
                    stunt_model,
                    clip: None,
                    generation: 0,
                    start_tick: tick,
                    elapsed_playback_ticks: 0,
                    duration_ticks: 0,
                    looping: false,
                    paused: false,
                });
            }
            bound_actors.sort_by_key(|a| a.entity);
        }
        // The player and the party as the conversation finds them, to be put
        // back when it ends if they have not moved (ADR-0018 amendment 7).
        let found: Vec<FacingRestore> = {
            let mut ids = self.control.party().to_vec();
            ids.extend(self.player());
            ids.sort_unstable();
            ids.dedup();
            ids.into_iter()
                .filter_map(|id| {
                    self.entities.get(&id).map(|e| FacingRestore {
                        entity: id,
                        position: e.position,
                        facing: e.facing,
                        set: e.facing,
                    })
                })
                .collect()
        };
        let Some(s) = self.script.as_deref_mut() else {
            return;
        };
        s.dialogue_stats.participants_unresolved += stunt_retarget_missing;
        s.dialogue_stats.stunt_retarget_missing += stunt_retarget_missing;
        s.dialogue_stats.stunt_sources_missing += stunt_sources_missing;
        s.dialogue_stats.stunt_duplicate_bindings += stunt_duplicate_bindings;
        s.dialogue.last_conversation = s.dialogue.last_conversation.saturating_add(1);
        let id = ConversationId(s.dialogue.last_conversation);
        s.dialogue.last_dialogue.clone_from(&req.dialogue);
        let staging = if d.stages_actors() {
            Some(super::DialogueStaging {
                conversation: id,
                actors: bound_actors,
            })
        } else {
            None
        };
        let source_key = match req.source {
            DialogueStartSource::Action { .. } => "action",
            DialogueStartSource::Begin {
                in_dialog_hook: true,
                ..
            } => "begin_hook",
            DialogueStartSource::Begin { .. } => "begin",
            _ => "other",
        };
        bump(&mut s.dialogue_stats.started, source_key);
        // Strings heard before the conversation are stale for its two parties
        // (KotOR.js `ActionDialogObject` empties `heardStrings` of the owner
        // and the listener when it starts). Only shouts: the hook that
        // fires for the conversation itself carries no listen pattern.
        let parties = [Some(req.owner), req.listener.map(ScriptObject::Entity)];
        let before = s.queue.len();
        s.queue.retain(|_, job| {
            !matches!(job, crate::script::Job::Hook {
                owner,
                hook: ScriptHook::Dialogue,
                data,
            } if data.listen_pattern.is_some() && parties.contains(&Some(*owner)))
        });
        let dropped = (before - s.queue.len()) as u64;
        s.dialogue.active = Some(Conversation {
            id,
            dialogue: req.dialogue.clone(),
            digest: d.digest.clone(),
            kind: provisional,
            owner: req.owner,
            listener: req.listener,
            source: req.source,
            node: DialogueNodeId(s.dialogue.last_node),
            entry: 0,
            entry_path: Vec::new(),
            stale: BTreeSet::new(),
            speaker: None,
            node_listener: req.listener,
            text: DialogueText::default(),
            offered: Vec::new(),
            tokens: Vec::new(),
            phase: DialoguePhase::Speaking { ticks_left: 0 },
            timing: NodeTiming::Default,
            paused: false,
            skippable: d.skippable(),
            input: None,
            staging,
            active_camera: None,
            last_line: None,
            facing_restore: Vec::new(),
            shot_cycle: None,
        });
        self.ai.stats.dropped_at_conversation += dropped;
        // The starting entry: the target of the first starting link whose
        // condition passes. Conditions run with the conversation active, as
        // before; what they emit is kept for after `DialogueStarted`, so the
        // event order is as it was.
        let links: Vec<_> = d.starting().to_vec();
        let mark = self.out.len();
        let start = self.first_entry(&d, &links, true);
        let from_conditions: Vec<CoreEvent> = self.out.drain(mark..).collect();
        // The kind is the chosen entry's (KotOR.js `CutsceneManager`
        // `startingEntry.isBarkDialog()`): a one-liner reached by a
        // condition, such as a line for a fight, plays as a bark even when
        // the dialogue's other openings are full conversations.
        let kind = start.map_or(provisional, |e| d.kind_at(e, self.talk.as_deref()));
        if let Some(s) = self.script.as_deref_mut() {
            let carried = kind != DialogueKind::Bark;
            if let Some(c) = s.dialogue.active.as_mut() {
                c.kind = kind;
                if carried {
                    // A conversation that follows one just ended takes its
                    // facings over, so the player is put back, in the end, to
                    // how the first found it.
                    s.dialogue.carried_until = None;
                    let mut kept = std::mem::take(&mut s.dialogue.carried_facing);
                    for f in found {
                        if !kept.iter().any(|r| r.entity == f.entity) {
                            kept.push(f);
                        }
                    }
                    kept.sort_by_key(|r| r.entity);
                    c.facing_restore = kept;
                }
            }
        }
        if kind != DialogueKind::Bark {
            self.control.set_context(PlayContext::Conversation {
                owner: req.owner,
                speaker: None,
            });
            self.control.set_camera(CameraOwner::Content);
            if let Some(leader) = self.control.leader() {
                self.stop_steer(leader, SteerStopReason::Conversation);
                self.stop_ordered_walk(leader);
            }
        }
        self.out.push(CoreEvent::DialogueStarted {
            tick,
            conversation: id,
            dialogue: req.dialogue,
            owner: req.owner,
            listener: req.listener,
            kind,
            source: req.source,
        });
        self.out.extend(from_conditions);
        match start {
            Some(e) => {
                if kind != DialogueKind::Bark {
                    self.clear_ended_line_fade();
                }
                self.enter_entry(&d, e);
            }
            None => self.end_conversation(DialogueEndReason::NoStartingEntry),
        }
    }

    /// Starting links and links after a reply both select the first entry
    /// whose named speaker is present and whose condition passes. The
    /// speaker is resolved before the condition runs; a link whose named
    /// speaker is absent is passed over without running its condition
    /// (ADR-0018 amendment 43).
    fn first_entry(
        &mut self,
        d: &LoadedDialogue,
        links: &[cotoroid_formats::dlg::DlgLink],
        opening: bool,
    ) -> Option<usize> {
        let len = d.dlg.entries.len();
        let owner = self.active().map(|c| c.owner);
        for link in links {
            let Some(target) = link
                .index
                .and_then(|i| usize::try_from(i).ok())
                .filter(|i| *i < len)
            else {
                continue;
            };
            let named = d
                .entry(target)
                .and_then(|n| n.speaker.as_deref())
                .map(str::trim)
                .filter(|t| !t.is_empty());
            if let Some(tag) = named
                && self.game.traits().absent_speaker_passes_over
                && owner.is_none_or(|o| self.speaker_by_tag(o, tag).is_none())
            {
                if let Some(s) = self.script.as_deref_mut() {
                    // Who is present is no getter call: a pick that skipped
                    // a link for it cannot be checked (ADR-0046 am. 2).
                    if let Some(t) = s.read_trace.as_mut() {
                        t.unchecked = true;
                    }
                    if opening {
                        s.dialogue_stats.starts_without_speaker += 1;
                    } else {
                        s.dialogue_stats.participants_unresolved += 1;
                    }
                }
                continue;
            }
            if !self.link_passes(link) {
                continue;
            }
            return Some(target);
        }
        None
    }

    /// Whether a link is offered. KotOR I: its one `Active` condition (an
    /// empty one passes). KotOR II files add `Not`, `Active2`, `Not2` and
    /// `Logic`: each populated slot runs with its own parameters, in order,
    /// and its result is negated when its `Not` is set; two results combine
    /// by `Logic` (0 or absent AND, otherwise OR). The
    /// second populated slot always runs, even when the first settles the
    /// answer. A script that fails counts as false and is not negated
    /// (open in the research).
    fn link_passes(&mut self, link: &cotoroid_formats::dlg::DlgLink) -> bool {
        let first = LoadedDialogue::link_condition(link);
        let second = LoadedDialogue::link_condition2(link);
        match (first, second) {
            (None, None) => true,
            (Some(a), None) => self.signed_condition(a, &link.params, link.not),
            (None, Some(b)) => self.signed_condition(b, &link.params2, link.not2),
            (Some(a), Some(b)) => {
                let or = link.logic.unwrap_or(0) != 0;
                let a_result = self.signed_condition(a, &link.params, link.not);
                let b_result = self.signed_condition(b, &link.params2, link.not2);
                if or {
                    a_result || b_result
                } else {
                    a_result && b_result
                }
            }
        }
    }

    /// One condition script of a link with its parameters and `Not`.
    fn signed_condition(
        &mut self,
        script: String,
        params: &cotoroid_formats::dlg::ScriptParams,
        not: Option<u8>,
    ) -> bool {
        self.condition_run(script, params)
            .is_some_and(|v| v != (not.unwrap_or(0) != 0))
    }

    /// Runs a condition with the owner as `OBJECT_SELF` and the given
    /// parameters. `Some(passed)`, or `None` if it failed (counted,
    /// `DialogueConditionFailed`).
    fn condition_run(
        &mut self,
        script: String,
        params: &cotoroid_formats::dlg::ScriptParams,
    ) -> Option<bool> {
        let tick = self.tick();
        let (owner, id) = self.active().map(|c| (c.owner, c.id))?;
        let program = self
            .script
            .as_deref()
            .and_then(|s| s.engine.program(&script).cloned());
        if let Some(s) = self.script.as_deref_mut() {
            s.dialogue_stats.conditions += 1;
        }
        let failure = match program {
            None => Some(ConditionFailure::ProgramMissing),
            Some(p) => match self.run_with_params(
                &p,
                owner,
                ScriptSource::Dialogue(DialogueScript::Condition),
                params,
            ) {
                RunEnd::Completed(Some(v)) => return Some(v != 0),
                RunEnd::Completed(None) => Some(ConditionFailure::NoValue),
                RunEnd::Aborted => Some(ConditionFailure::Aborted),
                RunEnd::BudgetExhausted => Some(ConditionFailure::BudgetExhausted),
                RunEnd::Refused => Some(ConditionFailure::Refused),
            },
        };
        if let Some(f) = failure {
            if let Some(s) = self.script.as_deref_mut() {
                bump(&mut s.dialogue_stats.conditions_failed, failure_name(f));
                if f == ConditionFailure::ProgramMissing {
                    bump(&mut s.dialogue_stats.scripts_missing, "condition");
                }
            }
            self.out.push(CoreEvent::DialogueConditionFailed {
                tick,
                conversation: id,
                script,
                failure: f,
            });
        }
        None
    }

    /// A node's action scripts: `Script`, then (KotOR II) `Script2`, each
    /// with its own parameters. `Script2` is attempted after `Script` without
    /// a check of the conversation between them, so it runs even if the first
    /// ended or replaced the conversation.
    fn node_scripts(&mut self, owner: ScriptObject, node: &DlgNode) {
        self.conversation_script_with(
            owner,
            LoadedDialogue::node_script(node),
            DialogueScript::Node,
            &node.script_params,
        );
        self.conversation_script_with(
            owner,
            LoadedDialogue::node_script2(node),
            DialogueScript::Node,
            &node.script2_params,
        );
    }

    /// Binds `params` as the latest tuple (readable through
    /// `GetScriptParameter` and `GetScriptStringParameter`),
    /// then runs `program`. The tuple stays bound afterwards, for
    /// scripts it starts and later ordinary calls, until the next binding.
    fn run_with_params(
        &mut self,
        program: &std::sync::Arc<cotoroid_ncs::vm::Program>,
        owner: ScriptObject,
        source: ScriptSource,
        params: &cotoroid_formats::dlg::ScriptParams,
    ) -> RunEnd {
        if let Some(s) = self.script.as_deref_mut() {
            s.dialogue.bound_params = super::ScriptCallParams {
                ints: params.values(),
                text: params.string().to_owned(),
            };
        }
        self.run_program(program, None, owner, source, EventData::default())
    }

    /// Runs a node, end or abort script with `owner` as `OBJECT_SELF`.
    fn conversation_script(
        &mut self,
        owner: ScriptObject,
        script: Option<String>,
        role: DialogueScript,
    ) {
        self.conversation_script_with(
            owner,
            script,
            role,
            &cotoroid_formats::dlg::ScriptParams::default(),
        );
    }

    /// [`Self::conversation_script`] with the script's parameters.
    fn conversation_script_with(
        &mut self,
        owner: ScriptObject,
        script: Option<String>,
        role: DialogueScript,
        params: &cotoroid_formats::dlg::ScriptParams,
    ) {
        let Some(script) = script else {
            return;
        };
        if !self.object_exists(owner) {
            return;
        }
        let program = self
            .script
            .as_deref()
            .and_then(|s| s.engine.program(&script).cloned());
        let Some(s) = self.script.as_deref_mut() else {
            return;
        };
        let key = match role {
            DialogueScript::Node => "node",
            DialogueScript::End => "end",
            DialogueScript::Abort => "abort",
            DialogueScript::Condition => "condition",
        };
        let Some(p) = program else {
            bump(&mut s.dialogue_stats.scripts_missing, key);
            return;
        };
        if role == DialogueScript::Node {
            s.dialogue_stats.node_scripts += 1;
        } else {
            s.dialogue_stats.end_scripts += 1;
        }
        let _ = self.run_with_params(&p, owner, ScriptSource::Dialogue(role), params);
    }

    /// A node's plot experience (ADR-0018 amendment 8): `PlotIndex` is a
    /// row of `plot.2da`; the player is given floor(`xp` x percent / 100) of that row
    /// the share being `PlotXPPercentage` (a
    /// fraction, taken to the nearest millionth), through `award_plot_experience`
    /// (every companion gets its share). Paid each
    /// time the node is entered (provisional).
    fn node_plot_xp(&mut self, node: &DlgNode) {
        let Some(index) = node.plot_index.filter(|p| *p >= 0) else {
            return;
        };
        if let Some(s) = self.script.as_deref_mut() {
            s.dialogue_stats.plot_xp_nodes += 1;
        }
        let Some(xp) = self.objects.plot.xp_at(index) else {
            if let Some(s) = self.script.as_deref_mut() {
                s.dialogue_stats.plot_xp_unknown += 1;
            }
            return;
        };
        // The fraction is an `f32`: millionths absorb its rounding noise
        // (0.7 is 0.69999999) before the floor.
        let millionths = (f64::from(node.plot_xp_percentage.unwrap_or(0.0)) * 1_000_000.0)
            .round()
            .clamp(0.0, 4e12);
        #[allow(clippy::cast_possible_truncation)]
        let amount = crate::spawn::PlotTable::award_ratio(xp, millionths as i64, 1_000_000);
        if amount == 0 {
            return;
        }
        if self.award_plot_experience(amount)
            && let Some(s) = self.script.as_deref_mut()
        {
            s.dialogue_stats.plot_xp_paid += i64::from(amount);
        }
    }

    /// A node's quest fields, applied as `AddJournalQuestEntry(Quest,
    /// QuestEntry, FALSE)` would.
    fn node_quest(&mut self, node: &DlgNode) {
        self.node_plot_xp(node);
        let Some(tag) = node.quest.as_deref().filter(|q| !q.trim().is_empty()) else {
            return;
        };
        if let Some(s) = self.script.as_deref_mut() {
            s.dialogue_stats.quest_updates += 1;
        }
        let state = i32::try_from(node.quest_entry.unwrap_or(0)).unwrap_or(i32::MAX);
        self.add_journal_entry(tag, state, false, JournalSource::Dialogue);
    }

    /// An entity by tag (first in handle order, case ignored).
    fn by_tag(&self, tag: &str) -> Option<EntityId> {
        self.script
            .as_deref()?
            .tags
            .get(&tag.to_ascii_lowercase())?
            .first()
            .copied()
    }

    /// The object a speaker tag names (ADR-0018 amendment 43): `OWNER`
    /// is the conversation's owner; any other tag is the valid object with
    /// that tag nearest to the owner (the owner itself, at distance zero,
    /// when it carries the tag), case ignored. Ties go to the lowest
    /// handle. The world holds one area, the owner's. An owner with no
    /// position (the area or module) leaves the first in handle order.
    fn speaker_by_tag(&self, owner: ScriptObject, tag: &str) -> Option<EntityId> {
        if tag.eq_ignore_ascii_case(SPEAKER_OWNER_TAG) {
            return match owner {
                ScriptObject::Entity(id) => Some(id),
                _ => None,
            };
        }
        let ids = self
            .script
            .as_deref()?
            .tags
            .get(&tag.to_ascii_lowercase())?;
        let origin = match owner {
            ScriptObject::Entity(id) => self.entities.get(&id).map(|e| e.position),
            _ => None,
        };
        let Some(o) = origin else {
            return ids
                .iter()
                .copied()
                .find(|id| self.entities.contains_key(id));
        };
        ids.iter()
            .copied()
            .filter_map(|id| {
                let p = self.entities.get(&id)?.position;
                let d = |a: i64, b: i64| i128::from(a) - i128::from(b);
                let (dx, dy, dz) = (d(p.x_mm, o.x_mm), d(p.y_mm, o.y_mm), d(p.z_mm, o.z_mm));
                Some((dx * dx + dy * dy + dz * dz, id))
            })
            .min()
            .map(|(_, id)| id)
    }

    /// A named speaker has already been checked during entry selection.
    /// An empty speaker tag uses the conversation's owner, and so does a
    /// tag that matches nothing in a game whose conversations speak such
    /// lines (`GameTraits::absent_speaker_passes_over` false: KotOR II,
    /// provisional).
    pub(super) fn resolve_speaker(
        &self,
        owner: ScriptObject,
        tag: Option<&str>,
    ) -> Option<EntityId> {
        if let Some(tag) = tag.map(str::trim).filter(|t| !t.is_empty()) {
            let found = self.speaker_by_tag(owner, tag);
            if found.is_some() || self.game.traits().absent_speaker_passes_over {
                return found;
            }
        }
        match owner {
            ScriptObject::Entity(id) => Some(id),
            _ => None,
        }
    }

    /// Whether an entry names a speaker that must be found, in a game
    /// whose conversations pass over an absent one.
    fn names_speaker(&self, tag: Option<&str>) -> bool {
        self.game.traits().absent_speaker_passes_over
            && tag.map(str::trim).is_some_and(|t| !t.is_empty())
    }

    /// The explicit listener of an entry: `PLAYER` is the player, any other
    /// non-empty tag is looked up. `None` when the entry names none or the
    /// tag does not resolve (counted), in which case the roles decide
    /// ([`Self::role_listener`]).
    fn explicit_listener(&mut self, tag: Option<&str>) -> Option<EntityId> {
        let tag = tag.map(str::trim).filter(|t| !t.is_empty())?;
        if tag.eq_ignore_ascii_case(LISTENER_PLAYER_TAG) {
            return self.player();
        }
        let found = self.by_tag(tag);
        if found.is_none()
            && let Some(s) = self.script.as_deref_mut()
        {
            s.dialogue_stats.participants_unresolved += 1;
        }
        found
    }

    /// The listener of a line that names none (provisional):
    /// the first line addresses the initial participant; a later
    /// line by the same speaker keeps the previous line's listener; a
    /// changed speaker addresses the preceding speaker.
    fn role_listener(
        speaker: Option<EntityId>,
        last: Option<LineRoles>,
        initial: Option<EntityId>,
    ) -> Option<EntityId> {
        match last {
            None => initial,
            Some(l) if l.speaker == speaker => l.listener.or(initial),
            Some(l) => l.speaker.or(initial),
        }
    }

    /// Resolves an AnimList or StuntList participant tag to an existing entity.
    /// Follows KotOR resolution: `"owner"` -> owner entity, `"player"` -> player
    /// or listener, else by tag in handle order.
    pub(crate) fn resolve_participant_entity(
        &self,
        tag: Option<&str>,
        owner: ScriptObject,
        player_or_listener: Option<EntityId>,
    ) -> Option<EntityId> {
        let tag = tag.map(str::trim).filter(|t| !t.is_empty())?;
        let candidate = if tag.eq_ignore_ascii_case("owner") {
            match owner {
                ScriptObject::Entity(e) => Some(e),
                _ => None,
            }
        } else if tag.eq_ignore_ascii_case(LISTENER_PLAYER_TAG) {
            self.player().or(player_or_listener)
        } else {
            self.by_tag(tag)
        };
        candidate.filter(|e| self.entities.contains_key(e))
    }

    /// Speaker and listener turn to face each other (cinematic
    /// conversations without an animated cut), unless locked
    /// (`SetLockOrientationInDialog`; KotOR.js `showEntry`).
    fn face_each_other(&mut self, speaker: Option<EntityId>, listener: Option<EntityId>) {
        let (Some(a), Some(b)) = (speaker, listener) else {
            return;
        };
        if a == b {
            return;
        }
        let locked = |w: &World, id: EntityId| {
            w.script
                .as_deref()
                .is_some_and(|s| s.dialogue.lock_orientation.contains(&id))
        };
        let turns = |w: &World, id: EntityId| {
            w.entities
                .get(&id)
                .is_some_and(|e| matches!(e.kind, EntityKind::Creature | EntityKind::Player))
        };
        let (Some(pa), Some(pb)) = (
            self.entities.get(&a).map(|e| e.position),
            self.entities.get(&b).map(|e| e.position),
        ) else {
            return;
        };
        for (who, from, to) in [(a, pa, pb), (b, pb, pa)] {
            if turns(self, who)
                && !locked(self, who)
                && let Some(f) = facing_from_direction(to.x_mm - from.x_mm, to.y_mm - from.y_mm)
                && let Some(e) = self.entities.get_mut(&who)
            {
                e.facing = f;
            }
        }
    }

    /// Turns the player and the party back to what they faced when the
    /// conversation found them, for each one only if it is still where it
    /// was found, is alive, and nothing turned it after the conversation
    /// ended (ADR-0018 amendment 7). A turn inside the conversation, by the
    /// conversation or a cutscene script, is undone; a move wins.
    fn restore_facings(&mut self, kept: Vec<FacingRestore>) {
        for r in kept {
            let who = r.entity;
            let dead = self.sheet(who).is_some_and(|s| s.is_dead());
            let Some(e) = self.entities.get_mut(&who) else {
                continue;
            };
            let (dx, dy) = (
                e.position.x_mm - r.position.x_mm,
                e.position.y_mm - r.position.y_mm,
            );
            let near = dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy))
                <= FACING_RESTORE_RADIUS_MM * FACING_RESTORE_RADIUS_MM;
            if near && !dead && e.facing == r.set {
                e.facing = r.facing;
            }
        }
    }

    /// Turns back the facings an ended conversation kept for a conversation
    /// that might follow, once the time for one to start has passed
    /// ([`FACING_HANDOVER_TICKS`]). A conversation that starts first takes
    /// them over instead (`start_conversation`).
    fn settle_carried_facing(&mut self) {
        let tick = self.tick();
        let Some(s) = self.script.as_deref_mut() else {
            return;
        };
        let Some(until) = s.dialogue.carried_until else {
            return;
        };
        if until > tick {
            return;
        }
        s.dialogue.carried_until = None;
        let kept = std::mem::take(&mut s.dialogue.carried_facing);
        self.restore_facings(kept);
    }

    /// The length of entry `i`'s line and its source (ADR-0018 decision 5).
    fn line_length(&self, d: &LoadedDialogue, i: usize) -> (u64, NodeTiming) {
        let Some(node) = d.entry(i) else {
            return (DEFAULT_LINE_TICKS, NodeTiming::Default);
        };
        // A line that waits for the clip an earlier line began lasts what is
        // left of it; one that is over times nothing.
        if node.wait_flags.unwrap_or(0) & super::cameras::WAIT_ANIM_FINISH != 0
            && let Some(running) =
                Self::camera_animation_of(d, node, false).and_then(|a| self.clip_going_on(d, a))
            && let Some(ticks) = running.shot.animation.and_then(|a| d.camera_clip_ticks(a))
            && let Some(left) = ticks
                .checked_sub(running.elapsed_playback_ticks)
                .filter(|t| *t > 0)
        {
            return (left, NodeTiming::CameraAnimation);
        }
        if let Some(ticks) = d.camera_animation_ticks(node) {
            return (ticks, NodeTiming::CameraAnimation);
        }
        // A `Delay` other than none sets `WaitFlags` bit 16,
        // which selects the explicit delay over the voice-over.
        let explicit = super::cameras::explicit_delay(node.delay, node.wait_flags);
        if !explicit && let Some(a) = d.audio.get(i).and_then(Option::as_ref) {
            return (ms_to_ticks(a.ms), NodeTiming::VoiceOver);
        }
        if let Some(delay) = node.delay.filter(|d| *d != DELAY_NONE && *d != 0) {
            return (
                u64::from(delay).saturating_mul(u64::from(crate::world::TICK_RATE_HZ)),
                NodeTiming::Delay,
            );
        }
        let chars = text_chars(self.talk.as_deref(), node.text.as_ref());
        if blank_line(node, chars) {
            return (0, NodeTiming::Text);
        }
        match chars {
            Some(chars) => (text_ticks(chars), NodeTiming::Text),
            None => (DEFAULT_LINE_TICKS, NodeTiming::Default),
        }
    }

    /// What a cut to `node` does to the video effect a script enabled
    /// A dynamic shot clears it, and so does a placed one
    /// that asks for a row of its own; a held shot (angle 5), a camera
    /// animation and a placed shot that names no row keep it. For an entry
    /// this runs before the entry's own script: an effect that script
    /// enables shows on the entry, dynamic or not, until the next cut
    /// (ADR-0029 amendment 20).
    fn cut_script_video_effect(
        &mut self,
        d: &LoadedDialogue,
        node: &DlgNode,
        kind: DialogueKind,
        reply_wait: bool,
    ) {
        if self.presentation.video_effect.is_none() {
            return;
        }
        let angle = node.camera_angle.unwrap_or(0);
        let animation = Self::camera_animation_of(d, node, reply_wait);
        let clears = if angle == PLACEABLE_CAMERA_ANGLE {
            node.cam_vid_effect
                .is_some_and(|e| e >= 0 || (e == -1 && kind == DialogueKind::Computer))
        } else {
            angle != super::cameras::HELD_CAMERA_ANGLE
                && super::cameras::is_dynamic_framing(angle, animation)
        };
        if clears {
            self.set_video_effect(None);
        }
    }

    /// The camera animation the shot of `node` plays, if it plays one: its
    /// `CameraAnimation` in a conversation marked `AnimatedCut`, but never on
    /// the reply-wait shot, and at angle 4 without the mark and on a reply as
    /// well (ADR-0029 amendments 29 and 31). Otherwise the node's own angle
    /// frames the shot.
    fn camera_animation_of(d: &LoadedDialogue, node: &DlgNode, reply_wait: bool) -> Option<u16> {
        let by_angle = node.camera_angle == Some(super::cameras::ANIMATED_CAMERA_ANGLE);
        super::cameras::played_camera_animation(
            node.camera_animation,
            by_angle || (d.is_animated_cut() && !reply_wait),
        )
    }

    /// The camera clip in force that a shot with animation `id` goes on with:
    /// any, for an id that names no camera clip (`goes_on_with_the_clip`), and
    /// the id's own while it is not over (ADR-0029 amendment 31). `None` when
    /// the shot begins a clip.
    fn clip_going_on(&self, d: &LoadedDialogue, id: u16) -> Option<&super::ActiveCamera> {
        let c = self.active()?;
        let camera = c.active_camera.as_ref()?;
        let running = camera.shot.animation?;
        let goes_on = super::cameras::goes_on_with_the_clip(id)
            || (running == id
                && d.camera_clip_ticks(id)
                    .is_some_and(|ticks| camera.elapsed_playback_ticks < ticks));
        (camera.conversation == c.id && goes_on).then_some(camera)
    }

    /// One camera cut of the conversation in progress: the shot of `node`
    /// (an entry as it is presented, or the first offered reply when the
    /// player's reply is awaited, `reply_wait`), with the conversation's
    /// shot cycle advanced, the framing subjects' close-up
    /// pullbacks and the video effect rules. `speaker` and
    /// `listener` are the cut's own: for a reply-wait cut, the entry's
    /// listener and speaker.
    fn cut_camera(
        &mut self,
        d: &Arc<LoadedDialogue>,
        node: &DlgNode,
        node_id: DialogueNodeId,
        speaker: Option<EntityId>,
        listener: Option<EntityId>,
        reply_wait: bool,
    ) {
        let tick = self.tick();
        let Some((id, owner, node_listener, paused, previous_effect, computer)) =
            self.active().map(|c| {
                (
                    c.id,
                    c.owner,
                    c.node_listener,
                    c.paused,
                    c.active_camera.as_ref().and_then(|a| a.shot.video_effect),
                    c.kind == DialogueKind::Computer,
                )
            })
        else {
            return;
        };
        let authored = node.camera_angle.unwrap_or(0);
        let animation = Self::camera_animation_of(d, node, reply_wait);
        let dynamic = super::cameras::is_dynamic_framing(authored, animation);
        // The clip that runs on under this node, from where it is.
        let (animation, start_tick, elapsed_playback_ticks) =
            match animation.and_then(|a| self.clip_going_on(d, a)) {
                Some(a) => (a.shot.animation, a.start_tick, a.elapsed_playback_ticks),
                None => (animation, tick, 0),
            };
        // Every cut advances the cycle, whatever the node's angle.
        let angle = self.active_mut().map(|c| {
            let name = &c.dialogue;
            c.shot_cycle
                .get_or_insert_with(|| super::cameras::ShotCycle::seeded(name))
                .cut(authored, reply_wait)
        });
        // The close-up pullback of the animation a node gives a participant.
        let pullback = |who: Option<EntityId>| -> Option<i32> {
            let who = who?;
            let table = self.dialog_pullbacks.as_ref()?;
            let anim = node.anims.iter().find(|a| {
                self.resolve_participant_entity(a.participant.as_deref(), owner, node_listener)
                    == Some(who)
            })?;
            let row = super::cameras::dialog_animation_row(anim.animation?)?;
            // The animations the core plays (ADR-0031) are the ones whose
            // row it reads.
            let known = crate::script::animation::DIALOG_ANIMS
                .iter()
                .any(|s| u32::try_from(s.id) == Ok(row));
            known.then(|| table.get(&row).copied()).flatten()
        };
        let (speaker_pullback_mm, listener_pullback_mm) = if dynamic {
            (pullback(speaker), pullback(listener))
        } else {
            (None, None)
        };
        let video_effect = if dynamic {
            None
        } else {
            match node.cam_vid_effect {
                Some(effect) if effect >= 0 => Some(effect),
                // A computer conversation's placed
                // shot clears the effect and asks for row 0 for -1 (-2 keeps).
                Some(-1) if authored == PLACEABLE_CAMERA_ANGLE && computer => Some(0),
                // In the standard presentation a placed shot
                // keeps the effect in force for -1 and -2 alike.
                Some(-1 | -2) if authored == PLACEABLE_CAMERA_ANGLE => previous_effect,
                _ => None,
            }
        };
        let static_camera = node
            .camera_id
            .filter(|c| *c >= 0)
            .and_then(|c| self.script.as_deref().and_then(|s| s.dialogues.camera(c)));
        let shot = CameraShot {
            angle: authored,
            camera_id: node.camera_id.filter(|c| *c >= 0),
            static_camera,
            animation,
            model: d.camera_model(),
            // `CamFieldOfView` is overwritten at load and
            // never read; a dynamic shot is 55 degrees.
            field_of_view_millideg: None,
            video_effect,
            // The offsets belong to dynamic framing only.
            camera_height_offset_mm: dynamic
                .then(|| {
                    node.cam_height_offset
                        .and_then(super::cameras::height_offset_mm)
                })
                .flatten(),
            target_height_offset_mm: dynamic
                .then(|| {
                    node.tar_height_offset
                        .and_then(super::cameras::height_offset_mm)
                })
                .flatten(),
            cycled_angle: if dynamic && authored == 0 {
                angle
            } else {
                None
            },
            old_hit_check: d.dlg.header.old_hit_check.is_some_and(|f| f != 0),
            speaker_pullback_mm,
            listener_pullback_mm,
            reply_wait,
        };
        // A camera the entry's own script placed (`SetDialogPlaceableCamera`)
        // stands: the entry's cut comes before its script, only its event
        // comes after (ADR-0018 amendment 42). The video effect stays the
        // entry's.
        let placed = self
            .active()
            .filter(|_| !reply_wait)
            .and_then(|c| c.active_camera.as_ref())
            .filter(|a| a.conversation == id && a.node == node_id)
            .map(|a| a.shot.clone());
        let shot = match placed {
            Some(placed) => CameraShot {
                video_effect: shot.video_effect,
                ..placed
            },
            None => shot,
        };
        self.out.push(CoreEvent::DialogueCamera {
            tick,
            conversation: id,
            shot: shot.clone(),
        });
        if let Some(c) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.dialogue.active.as_mut())
        {
            c.active_camera = Some(super::ActiveCamera {
                conversation: id,
                node: node_id,
                shot,
                start_tick,
                elapsed_playback_ticks,
                paused,
            });
        }
    }

    fn enter_entry(&mut self, d: &Arc<LoadedDialogue>, i: usize) {
        let tick = self.tick();
        let Some(node) = d.entry(i).cloned() else {
            self.end_conversation(DialogueEndReason::Finished);
            return;
        };
        let Some((owner, listener, kind, id, last_line)) = self
            .active()
            .map(|c| (c.owner, c.listener, c.kind, c.id, c.last_line))
        else {
            return;
        };
        let speaker = self.resolve_speaker(owner, node.speaker.as_deref());
        // The speaker is resolved again as the entry is shown: a condition
        // that ran in between may have removed it, and the conversation
        // then ends at once (ADR-0018 amendment 43).
        if speaker.is_none() && self.names_speaker(node.speaker.as_deref()) {
            self.end_conversation(DialogueEndReason::Finished);
            return;
        }
        let node_listener = self
            .explicit_listener(node.listener.as_deref())
            .or_else(|| Self::role_listener(speaker, last_line, listener));
        let Some(s) = self.script.as_deref_mut() else {
            return;
        };
        s.dialogue.last_node = s.dialogue.last_node.saturating_add(1);
        let node_id = DialogueNodeId(s.dialogue.last_node);
        s.dialogue_stats.nodes += 1;
        let entry = u32::try_from(i).unwrap_or(u32::MAX);
        if let Some(c) = s.dialogue.active.as_mut() {
            c.node = node_id;
            c.entry = entry;
            if let Some(previous) = c.entry_path.iter().position(|&e| e == entry) {
                c.entry_path.truncate(previous + 1);
            } else {
                c.entry_path.push(entry);
            }
            c.speaker = speaker;
            c.node_listener = node_listener;
            c.last_line = Some(LineRoles {
                speaker,
                listener: node_listener,
            });
            c.text = text_of(&node);
            c.offered.clear();
            c.phase = DialoguePhase::Speaking { ticks_left: 0 };
        }
        if kind != DialogueKind::Bark {
            self.control
                .set_context(PlayContext::Conversation { owner, speaker });
        }
        if kind == DialogueKind::Cinematic && d.dlg.header.animated_cut.is_none_or(|a| a == 0) {
            self.face_each_other(speaker, node_listener);
        }
        // Before the line's script, so a fade the script asks for wins. Every
        // entry without a fade of its own, a blank one too, clears a line's fade
        // out still in force (ADR-0029 am. 16); a reply
        // never does (below).
        self.node_fade(&node, true);
        // Before the line's script too: the effect it enables is this entry's.
        if kind != DialogueKind::Bark {
            self.cut_script_video_effect(d, &node, kind, false);
        }
        self.node_quest(&node);
        self.node_scripts(owner, &node);
        // The conversation may have been replaced or ended by the script.
        if self.active().is_none_or(|c| c.node != node_id) {
            return;
        }
        let links: Vec<_> = d.entry_links(i).to_vec();
        let mut offered = Vec::new();
        for link in &links {
            let Some(r) = link.index.filter(|r| (*r as usize) < d.dlg.replies.len()) else {
                continue;
            };
            if self.link_passes(link) {
                offered.push(r);
            }
        }
        // Which recorded picks may now go elsewhere, for the spent marks of
        // this list (ADR-0046 amendment 2).
        let stale = match self.active().map(|c| c.dialogue.clone()) {
            Some(name) if !offered.is_empty() => self.stale_picks(&name, owner),
            _ => BTreeSet::new(),
        };
        let (ticks, timing) = self.line_length(d, i);
        let ticks = ticks.max(1);
        let Some(s) = self.script.as_deref_mut() else {
            return;
        };
        let tokens = s.dialogue.tokens();
        bump(&mut s.dialogue_stats.timing, timing_name(timing));
        if node.wait_flags.unwrap_or(0) & !super::cameras::WAIT_FLAGS_KNOWN != 0 {
            s.dialogue_stats.wait_flags_unread += 1;
        }
        let Some(c) = s.dialogue.active.as_mut() else {
            return;
        };
        s.dialogue
            .reply_records
            .entry(c.dialogue.clone())
            .or_default()
            .offered
            .insert(u32::try_from(i).unwrap_or(u32::MAX), offered.clone());
        c.offered = offered;
        c.stale = stale;
        c.tokens.clone_from(&tokens);
        c.phase = DialoguePhase::Speaking { ticks_left: ticks };
        c.timing = timing;
        let replies = c.reply_views(&s.dialogues, &s.dialogue.reply_records);
        let text = c.text;
        self.out.push(CoreEvent::DialogueNodeEntered {
            tick,
            conversation: id,
            node: node_id,
            entry,
            speaker,
            voice_resref: d
                .audio
                .get(i)
                .and_then(Option::as_ref)
                .map(|audio| audio.resref.clone()),
            lip_resrefs: d.lip_candidates(i),
            listener: node_listener,
            text,
            tokens,
            replies,
            ticks,
            timing,
        });
        if kind != DialogueKind::Bark {
            self.cut_camera(d, &node, node_id, speaker, node_listener, false);
        }
        for anim in &node.anims {
            let target =
                self.resolve_participant_entity(anim.participant.as_deref(), owner, node_listener);
            let Some(entity) = target else {
                if let Some(s) = self.script.as_deref_mut() {
                    s.dialogue_stats.participants_unresolved += 1;
                }
                continue;
            };
            let Some(anim_id) = anim.animation else {
                continue;
            };
            let staged_model = self
                .active()
                .and_then(|c| c.staging.as_ref())
                .and_then(|st| st.actor(entity))
                .map(|a| a.stunt_model.clone());
            // ADR-0033 amendment 2: in a conversation staged only by its
            // area-space stunt models, a clip that is not one of their own
            // plays on the actor's own model, as below.
            let staged_model = staged_model.filter(|stunt_model| {
                let stunt_anims = self.stunt_animations_for(d, entity, stunt_model);
                let stunt_anims = stunt_anims.as_deref();
                crate::script::animation::dialog_plan(u32::from(anim_id), stunt_anims, ticks)
                    .is_some_and(|plan| {
                        stunt_anims.is_some_and(|m| m.contains(&plan.name))
                            && !d.plays_own_clip(stunt_model, &plan.name)
                    })
                    || d.dlg.header.stages_stunt_actors()
            });
            if let Some(stunt_model) = staged_model {
                let stunt_anims = self.stunt_animations_for(d, entity, &stunt_model);
                let stunt_anims = stunt_anims.as_deref();
                if let Some(plan) =
                    crate::script::animation::dialog_plan(u32::from(anim_id), stunt_anims, ticks)
                {
                    if stunt_anims.is_some_and(|m| m.contains(&plan.name))
                        && d.plays_stunt_clip(&stunt_model, &plan.name)
                    {
                        // A line that names the clip its actor is playing goes
                        // on with it, as the camera does (ADR-0033
                        // amendment 6).
                        let going_on = self
                            .active()
                            .and_then(|c| c.staging.as_ref())
                            .and_then(|st| st.actor(entity))
                            .is_some_and(|a| a.is_playing(&plan.name));
                        if let Some(s) = self.script.as_deref_mut() {
                            s.dialogue_stats.node_animations += 1;
                        }
                        if going_on {
                            continue;
                        }
                        if let Some(s) = self.script.as_deref_mut() {
                            let conv_paused = s.dialogue.active.as_ref().is_some_and(|c| c.paused);
                            if let Some(actor) = s
                                .dialogue
                                .active
                                .as_mut()
                                .and_then(|c| c.staging.as_mut())
                                .and_then(|st| st.actor_mut(entity))
                            {
                                actor.clip = Some(plan.name.clone());
                                actor.generation = actor.generation.saturating_add(1);
                                actor.start_tick = tick;
                                actor.elapsed_playback_ticks = 0;
                                actor.duration_ticks = plan.play_ticks.unwrap_or(ticks);
                                actor.looping = plan.looping;
                                actor.paused = conv_paused;
                            }
                        }
                        self.out.push(CoreEvent::AnimationStarted {
                            tick,
                            entity,
                            animation: plan.name,
                            looping: plan.looping,
                            speed_milli: 1000,
                            ticks: plan.play_ticks,
                        });
                    } else if let Some(s) = self.script.as_deref_mut() {
                        s.dialogue_stats.stunt_clips_missing += 1;
                    }
                } else if let Some(s) = self.script.as_deref_mut() {
                    *s.dialogue_stats
                        .node_animations_unknown
                        .entry(u32::from(anim_id))
                        .or_insert(0) += 1;
                }
            } else if self.rise.is_lying(entity) {
                // (provisional): a node's gesture does not stand up a
                // participant a script has put down. The Leviathan's
                // `lev40_darthmala2` gives the thrown Carth `Pause` on the
                // lines while its scripts hold him `prone`; he gets up when
                // the scripted lying runs out (`crate::rise`).
                self.rise.stats.dialogue_skipped += 1;
            } else {
                let model = self
                    .script
                    .as_deref()
                    .and_then(|s| s.animations.get(&entity))
                    .map(Arc::as_ref);
                if let Some(plan) =
                    crate::script::animation::dialog_plan(u32::from(anim_id), model, ticks)
                {
                    if let Some(s) = self.script.as_deref_mut() {
                        s.dialogue_stats.node_animations += 1;
                    }
                    // ADR-0018 amendment 1: a looping clip plays for the line,
                    // which a pause holds (the 1-tick line Saul's death
                    // pauses on), so it carries no length; the next line or
                    // the conversation's end ends it.
                    self.out.push(CoreEvent::AnimationStarted {
                        tick,
                        entity,
                        animation: plan.name,
                        looping: plan.looping,
                        speed_milli: 1000,
                        ticks: if plan.looping { None } else { plan.play_ticks },
                    });
                } else if let Some(s) = self.script.as_deref_mut() {
                    *s.dialogue_stats
                        .node_animations_unknown
                        .entry(u32::from(anim_id))
                        .or_insert(0) += 1;
                }
            }
        }
    }

    /// The current line has ended (its time ran out, or a skip).
    fn line_ended(&mut self) {
        let tick = self.tick();
        let Some(c) = self.active().cloned() else {
            return;
        };
        let Some(d) = self.loaded(&c.dialogue) else {
            self.end_conversation(DialogueEndReason::Finished);
            return;
        };
        match c.offered.as_slice() {
            [] => self.end_conversation(DialogueEndReason::Finished),
            // A terminal's screen is read, not spoken: a blank string there is a [Continue]
            // the player presses (ADR-0018 amendment 17). A page with nothing on it either
            // passes (amendment 51).
            [only]
                if d.reply(*only as usize)
                    .is_none_or(|n| super::library::wordless(n, self.talk.as_deref()))
                    && !(c.kind == DialogueKind::Computer
                        && !d.entry(c.entry as usize).is_some_and(|n| {
                            super::library::wordless(n, self.talk.as_deref())
                        })
                        && (d.reply_has_blank_string(*only as usize)
                            || !d.reply_text(*only as usize).unwrap_or_default().is_empty())) =>
            {
                // The reply list was prepared, so it
                // takes its slot of the shot cycle (and the first-reply 2)
                // although no reply-wait shot is shown.
                if c.kind != DialogueKind::Bark
                    && let Some(node) = d.reply(*only as usize)
                {
                    let authored = node.camera_angle.unwrap_or(0);
                    if let Some(a) = self.active_mut() {
                        let name = &a.dialogue;
                        a.shot_cycle
                            .get_or_insert_with(|| super::cameras::ShotCycle::seeded(name))
                            .cut(authored, true);
                    }
                }
                self.take_reply(0, true);
            }
            _ => {
                if let Some(a) = self.active_mut() {
                    a.phase = DialoguePhase::AwaitingReply;
                }
                self.out.push(CoreEvent::DialogueAwaitingReply {
                    tick,
                    conversation: c.id,
                    node: c.node,
                });
                // The camera cuts to the first offered
                // reply's shot, the player speaking to the one who spoke.
                if c.kind != DialogueKind::Bark
                    && let Some(&first) = c.offered.first()
                    && let Some(node) = d.reply(first as usize).cloned()
                {
                    self.cut_script_video_effect(&d, &node, c.kind, true);
                    self.cut_camera(&d, &node, c.node, c.node_listener, c.speaker, true);
                }
            }
        }
    }

    /// The entry a taken reply opens ([`Self::first_entry`]). When its links
    /// have conditions, what they read is recorded as the reply's last pick
    /// (ADR-0046 amendment 2); nothing about the choice changes.
    fn pick_entry(
        &mut self,
        d: &LoadedDialogue,
        dialogue: &str,
        id: ConversationId,
        reply: u32,
        links: &[cotoroid_formats::dlg::DlgLink],
    ) -> Option<usize> {
        let conditioned = links.iter().any(LoadedDialogue::is_conditioned);
        if !conditioned {
            return self.first_entry(d, links, false);
        }
        if let Some(s) = self.script.as_deref_mut() {
            s.read_trace = Some(ReadTrace::default());
        }
        let picked = self.first_entry(d, links, false);
        let still = self.active().is_none_or(|a| a.id == id);
        if let Some(s) = self.script.as_deref_mut()
            && let Some(trace) = s.read_trace.take()
            && still
        {
            s.dialogue
                .reply_records
                .entry(dialogue.to_owned())
                .or_default()
                .picks
                .insert(
                    reply,
                    LastPick {
                        entry: picked.map(|e| u32::try_from(e).unwrap_or(u32::MAX)),
                        reads: trace.finish(),
                    },
                );
        }
        picked
    }

    /// The replies of `dialogue` whose last pick may now go elsewhere: a
    /// getter its conditions read answers differently now (ADR-0046
    /// amendment 2). A pick that could not be recorded is left to the walk
    /// over every entry its reply reached. Calls only getters.
    fn stale_picks(&mut self, dialogue: &str, owner: ScriptObject) -> BTreeSet<u32> {
        let picks: Vec<(u32, Vec<ReadCall>)> = self
            .script
            .as_deref()
            .and_then(|s| s.dialogue.reply_records.get(dialogue))
            .map(|r| {
                r.picks
                    .iter()
                    .filter_map(|(k, p)| Some((*k, p.reads.clone()?)))
                    .collect()
            })
            .unwrap_or_default();
        let mut stale = BTreeSet::new();
        for (reply, reads) in picks {
            if !self.reads_still_hold(owner, &reads) {
                stale.insert(reply);
            }
        }
        stale
    }

    fn take_reply(&mut self, index: u32, automatic: bool) {
        let tick = self.tick();
        let Some(c) = self.active().cloned() else {
            return;
        };
        let Some(d) = self.loaded(&c.dialogue) else {
            self.end_conversation(DialogueEndReason::Finished);
            return;
        };
        let Some(&reply) = c.offered.get(index as usize) else {
            return;
        };
        // The speaker of the entry the reply answers is resolved again; if
        // it is gone the conversation ends before the reply's script runs
        // (ADR-0018 amendment 43).
        let named = d.entry(c.entry as usize).and_then(|n| n.speaker.as_deref());
        if self.names_speaker(named)
            && self
                .speaker_by_tag(c.owner, named.unwrap_or_default().trim())
                .is_none()
        {
            self.end_conversation(DialogueEndReason::Finished);
            return;
        }
        if let Some(s) = self.script.as_deref_mut() {
            if automatic {
                s.dialogue_stats.replies_automatic += 1;
            } else {
                s.dialogue_stats.replies_chosen += 1;
            }
            let record = s
                .dialogue
                .reply_records
                .entry(c.dialogue.clone())
                .or_default();
            record.chosen.insert(reply);
            record.destinations.entry(reply).or_default();
        }
        self.out.push(CoreEvent::DialogueReplyChosen {
            tick,
            conversation: c.id,
            node: c.node,
            index,
            reply,
            automatic,
        });
        let Some(node) = d.reply(reply as usize).cloned() else {
            self.end_conversation(DialogueEndReason::Finished);
            return;
        };
        // A reply with text is a line of the initial participant, addressed
        // to the one who just spoke; the next entry's roles
        // follow from it. A reply without text is no line.
        if !super::library::wordless(&node, self.talk.as_deref())
            && let Some(a) = self.active_mut()
        {
            a.last_line = Some(LineRoles {
                speaker: a.listener,
                listener: a.speaker,
            });
        }
        self.node_fade(&node, false);
        self.node_quest(&node);
        self.node_scripts(c.owner, &node);
        if self.active().is_none_or(|a| a.id != c.id) {
            return;
        }
        let links: Vec<_> = d.reply_links(reply as usize).to_vec();
        let picked = self.pick_entry(&d, &c.dialogue, c.id, reply, &links);
        match picked {
            Some(e) if self.active().is_some_and(|a| a.id == c.id) => {
                if let Some(s) = self.script.as_deref_mut() {
                    s.dialogue
                        .reply_records
                        .entry(c.dialogue)
                        .or_default()
                        .destinations
                        .entry(reply)
                        .or_default()
                        .insert(u32::try_from(e).unwrap_or(u32::MAX));
                }
                self.enter_entry(&d, e);
            }
            Some(_) => {}
            None => self.end_conversation(DialogueEndReason::Finished),
        }
    }

    /// Ends the conversation in progress: the state and the context are
    /// cleared first (so its end script may start another conversation),
    /// `DialogueEnded` is emitted, then the root end or abort script and
    /// the owner's end-of-dialogue hook run.
    pub fn end_conversation(&mut self, reason: DialogueEndReason) {
        let tick = self.tick();
        let Some(s) = self.script.as_deref_mut() else {
            return;
        };
        let Some(c) = s.dialogue.active.take() else {
            return;
        };
        bump(&mut s.dialogue_stats.ended, end_reason_name(reason));
        let d = s.dialogues.get(&c.dialogue).cloned();
        if c.kind != DialogueKind::Bark {
            self.control.set_context(PlayContext::World);
            self.control.set_camera(CameraOwner::Player);
            // A video effect ends with the conversation, whoever asked for
            // it, before the end script, which may enable one for the world
            // (ADR-0029 amendment 20).
            if self.presentation.video_effect.is_some() {
                self.set_video_effect(None);
            }
            // Fights that began during the scene reach the party now
            // (ADR-0027 amendment 7).
            self.renotice_after_scene();
        }
        self.out.push(CoreEvent::DialogueEnded {
            tick,
            conversation: c.id,
            reason,
        });
        let (script, role) = match reason {
            DialogueEndReason::Finished | DialogueEndReason::NoStartingEntry => {
                (d.as_ref().and_then(|d| d.end_script()), DialogueScript::End)
            }
            DialogueEndReason::PlayerAbort => (
                d.as_ref().and_then(|d| d.abort_script()),
                DialogueScript::Abort,
            ),
            _ => {
                self.release_line_fade();
                return;
            }
        };
        // The facing the conversation left, so a turn after it (by its end
        // script, a fight) wins over the restore (ADR-0018 amendment 7).
        let mut c = c;
        for r in &mut c.facing_restore {
            if let Some(e) = self.entities.get(&r.entity) {
                r.set = e.facing;
            }
        }
        self.conversation_script(c.owner, script, role);
        if let Some(s) = self.script.as_deref_mut() {
            s.dialogue.ending = Some(c.owner);
        }
        self.fire_hook(c.owner, ScriptHook::EndDialogue, EventData::default());
        if let Some(s) = self.script.as_deref_mut() {
            s.dialogue.ending = None;
        }
        self.release_line_fade();
        // The party members the conversation turned are put back
        // (ADR-0018 amendment 6), but not at once: an end script often starts
        // the next conversation a few ticks later (`AssignCommand`, an
        // action, a dialogue hook), and that one should inherit the
        // facings, so the player does not swing back and forth between the
        // two. They are kept for `FACING_HANDOVER_TICKS`
        // (`settle_carried_facing`). Only the three endings that run the end
        // path get here: a conversation that ended because its owner went (a
        // module change) or its content changed restores nothing.
        if !c.facing_restore.is_empty() {
            let until = Tick(tick.0.saturating_add(FACING_HANDOVER_TICKS));
            if let Some(s) = self.script.as_deref_mut() {
                s.dialogue.carried_facing = c.facing_restore;
                s.dialogue.carried_until = Some(until);
            }
        }
    }
}

/// Whether every starting link of `d` leads to a bark-shaped entry (a bark).
pub(super) fn starts_as_bark(d: &LoadedDialogue, talk: Option<&TalkTable>) -> bool {
    let mut starts = d
        .starting()
        .iter()
        .filter_map(|l| l.index.and_then(|i| usize::try_from(i).ok()))
        .peekable();
    starts.peek().is_some() && starts.all(|i| d.is_bark_entry(i, talk))
}
