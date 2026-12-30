// SPDX-License-Identifier: GPL-3.0-or-later

//! The dialogue runtime (ADR-0018, `specs/dialogue.md`).
//!
//! A conversation is started by content (`ActionStartConversation`,
//! `BeginConversation`, a creature's dialogue hook) and run by the core:
//! the starting entry is the first in `StartingList` order whose condition
//! passes; an entry's quest fields, its script and then its replies'
//! conditions run when it is entered; the line is timed (voice-over length,
//! else `Delay`, else a text-length rule); then the offered replies wait for
//! the player's [`SelectReply`](cotoroid_protocol::CoreCommand::SelectReply),
//! a single empty reply is taken automatically, and no reply ends the
//! conversation with its end script.
//!
//! # Where it sits in the tick (ADR-0018 decision 6)
//!
//! Phase 6, after the script phase: dialogue commands accepted in phase 1,
//! start requests made by actions (phase 2) and scripts (phase 5), and the
//! line timer are all handled once per tick, at its end, in a fixed order
//! (`World::dialogue_phase`). Jobs queued by dialogue scripts for "now" run
//! in the next tick's script phase.
//!
//! # Content
//!
//! Every conversation the module's objects can start is loaded with the
//! module ([`DialogueLibrary`]): the objects' `Conversation` fields and
//! every string constant of a loaded script that names a DLG in the stack,
//! closed over the scripts those conversations name. Nothing is read from
//! the resource stack during a tick.
//!
//! Nothing here reads a clock, iterates a hash container or names a tag,
//! resref or module of the game.

pub mod ahead;
pub mod cameras;
pub mod library;
mod runtime;
mod scene_lead;
pub mod text;

use std::collections::{BTreeMap, BTreeSet};

use crate::script::read_trace::ReadCall;
use cotoroid_protocol::{
    ActiveCameraView, CameraShot, ConversationId, DialogueKind, DialogueNodeId, DialoguePhase,
    DialogueStagingView, DialogueStartSource, DialogueText, EntityId, Facing, NodeTiming, Position,
    ReplyView, ScriptObject, StagedActorView, Tick, TokenValue,
};
use serde::{Deserialize, Serialize};

pub use library::{DialogueLibrary, DialogueLoadReport, LoadedDialogue};
pub use runtime::{PLACEABLE_CAMERA_ANGLE, end_reason_name, timing_name};
pub use text::TalkTable;

/// Length of a line with no voice-over, no `Delay` and no known text
/// length: 180 ticks (3 s, KotOR.js `ENTRY_DELAY`). **Provisional**: not yet checked against the original game.
pub const DEFAULT_LINE_TICKS: u64 = 180;
/// Text-length rule (no reference has one; **provisional**): a line
/// of `n` talk-table characters lasts `n * TEXT_TICKS_PER_CHAR` ticks
/// (15 characters a second), at least [`MIN_TEXT_TICKS`] and at most
/// [`MAX_TEXT_TICKS`].
pub const TEXT_TICKS_PER_CHAR: u64 = 4;
/// Shortest line under the text-length rule (3 s).
pub const MIN_TEXT_TICKS: u64 = 180;
/// Longest line under the text-length rule (30 s).
pub const MAX_TEXT_TICKS: u64 = 1_800;
/// `Delay` value meaning "none" (DLG spec).
pub const DELAY_NONE: u32 = 0xFFFF_FFFF;
/// The `Listener` tag that names the player (KotOR.js `DLGNode`; an engine
/// convention of the format, not a story tag).
pub const LISTENER_PLAYER_TAG: &str = "PLAYER";
/// The `Speaker` tag that names the conversation's owner (format convention).
pub const SPEAKER_OWNER_TAG: &str = "OWNER";
/// Most conversations a module loads (a bound on the closure).
pub const MAX_DIALOGUES: usize = 4_096;

/// Ticks of a duration in milliseconds: `round_half_even(ms * 60 / 1000)`,
/// at least 1.
#[must_use]
pub fn ms_to_ticks(ms: u64) -> u64 {
    // ms * 60 / 1000 = ms * 3 / 50; half-to-even on the remainder.
    let num = u128::from(ms) * 3;
    let q = num / 50;
    let r = num % 50;
    let q = if r > 25 || (r == 25 && q % 2 == 1) {
        q + 1
    } else {
        q
    };
    u64::try_from(q).unwrap_or(u64::MAX).max(1)
}

/// The text-length rule for a line of `chars` characters (see
/// [`TEXT_TICKS_PER_CHAR`]).
#[must_use]
pub fn text_ticks(chars: u64) -> u64 {
    chars
        .saturating_mul(TEXT_TICKS_PER_CHAR)
        .clamp(MIN_TEXT_TICKS, MAX_TEXT_TICKS)
}

/// Which conversations `SkipNode` is accepted for (ADR-0018 amendment 5). A
/// **host option** of the frontend, never saved, hashed or put in a snapshot;
/// the CLI and the playtest bot leave it at [`SkipPolicy::Content`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SkipPolicy {
    /// Only a conversation whose file is marked skippable (the default).
    #[default]
    Content,
    /// Every conversation, whatever its file says.
    All,
}

/// What the player asked of the conversation in this tick (applied in the
/// dialogue phase; never present between ticks).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DialogueInput {
    /// `SelectReply`: index into the offered replies.
    Reply(u32),
    /// `SkipNode`.
    Skip,
    /// `AbortConversation`.
    Abort,
}

/// The conversation in progress (save-relevant, ADR-0018 decision 1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conversation {
    /// Its identity.
    pub id: ConversationId,
    /// The DLG resref (lowercase).
    pub dialogue: String,
    /// SHA-256 of the DLG bytes it was started from (lowercase hex). A load
    /// whose library holds other bytes aborts it (`ContentChanged`).
    pub digest: String,
    /// Cinematic, computer or bark.
    pub kind: DialogueKind,
    /// `OBJECT_SELF` of its scripts.
    pub owner: ScriptObject,
    /// The object addressed (normally the player).
    pub listener: Option<EntityId>,
    /// What asked for it.
    pub source: DialogueStartSource,
    /// The current node.
    pub node: DialogueNodeId,
    /// The current entry's index.
    pub entry: u32,
    /// Entries on the current route, ending at `entry`. Returning to an entry
    /// already on the route drops the intervening entries.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    entry_path: Vec<u32>,
    /// (ADR-0046 amendment 2) The replies of this file whose last pick may
    /// now go elsewhere: a getter its conditions read answers differently.
    /// Worked out when the current reply
    /// list was offered.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    stale: BTreeSet<u32>,
    /// The current entry's speaker.
    pub speaker: Option<EntityId>,
    /// The current entry's listener.
    pub node_listener: Option<EntityId>,
    /// The current entry's text.
    pub text: DialogueText,
    /// The offered replies (indices into the reply list), in list order.
    pub offered: Vec<u32>,
    /// The custom tokens in force for the current line.
    pub tokens: Vec<TokenValue>,
    /// Speaking or awaiting a reply.
    pub phase: DialoguePhase,
    /// Where the line's length came from.
    pub timing: NodeTiming,
    /// Paused by `ActionPauseConversation`.
    pub paused: bool,
    /// The conversation's `Skippable` flag.
    pub skippable: bool,
    /// The player's accepted command of this tick (transient).
    pub input: Option<DialogueInput>,
    /// (v15) Staging state for animated cutscene participants (ADR-0033).
    #[serde(default)]
    pub staging: Option<DialogueStaging>,
    /// (v15) Active camera directive in force (ADR-0033).
    #[serde(default)]
    pub active_camera: Option<ActiveCamera>,
    /// (ADR-0018 amendment 6) The speaker and listener of the last line,
    /// from which the next line's roles follow. A player
    /// reply that has text counts as a line spoken by the initial
    /// participant. Left out of a save while unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_line: Option<LineRoles>,
    /// (ADR-0018 amendments 6 and 7) Where the player and each party member
    /// stood and faced when the conversation started, kept so the end can
    /// turn them back, in entity order (a list, not a map, so the state stays
    /// JSON-serialisable). Left out of a save while empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub facing_restore: Vec<FacingRestore>,
    /// (v43) The shot cycle: where the conversation's camera
    /// cuts stand in the angle table. Seeded at the first cut and left out of
    /// a save until then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot_cycle: Option<cameras::ShotCycle>,
}

/// (ADR-0018 amendment 6) The two roles of a line, as presented: who speaks
/// and who is addressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineRoles {
    /// The speaker.
    pub speaker: Option<EntityId>,
    /// The listener.
    pub listener: Option<EntityId>,
}

/// (ADR-0018 amendment 6) What the conversation needs to put an entity back
/// the way it found it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FacingRestore {
    /// The entity.
    pub entity: EntityId,
    /// Where the entity stood when the conversation started.
    pub position: Position,
    /// The facing it had then.
    pub facing: Facing,
    /// The facing it had when the conversation ended (until then, the facing
    /// it started with). A different facing when the restore is due means
    /// something turned it after the end (amendment 7).
    pub set: Facing,
}

/// How far (millimetres, in x/y) an entity may have drifted from where the
/// conversation found it and still be turned back at the end
/// (ADR-0018 amendments 6 and 7): further means a cutscene moved it, and it
/// keeps its new place and facing. **Provisional**.
pub const FACING_RESTORE_RADIUS_MM: i64 = 1_000;

/// How long (ticks) the facings of an ended conversation wait for a
/// conversation that its end starts before they are turned back
/// (ADR-0018 amendment 6): long enough for a start made through
/// `AssignCommand`, an action or a dialogue hook (two to four ticks) and one
/// that a `DelayCommand` or the opening's scripts start a second or so later
/// (7 ticks in `end_m01aa`, 57 in the Trask chain; 90 ticks is 1.5 s at 60 Hz).
/// **Provisional**.
pub const FACING_HANDOVER_TICKS: u64 = 90;

/// (v15) Authoritative playback state of a staged actor in an animated cutscene (ADR-0033).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagedActor {
    /// The entity participating in staging.
    pub entity: EntityId,
    /// The resolved stunt model resref (lowercase).
    pub stunt_model: String,
    /// Active animation clip name (lowercase), or `None` if awaiting first clip.
    pub clip: Option<String>,
    /// Generation counter incremented each time a new clip starts.
    pub generation: u64,
    /// Tick when the active clip started.
    pub start_tick: Tick,
    /// Playback ticks elapsed since the clip began; a script's pause of the
    /// conversation does not hold them (ADR-0018 amendment 53).
    pub elapsed_playback_ticks: u64,
    /// Duration of the active clip in ticks.
    pub duration_ticks: u64,
    /// Whether the active clip loops.
    pub looping: bool,
    /// True while the conversation is paused; the clip goes on.
    pub paused: bool,
}

impl StagedActor {
    /// Whether the actor is playing `clip` and has not come to its end.
    #[must_use]
    pub fn is_playing(&self, clip: &str) -> bool {
        self.clip.as_deref() == Some(clip)
            && (self.looping || self.elapsed_playback_ticks < self.duration_ticks)
    }

    /// Convert to snapshot protocol view.
    #[must_use]
    pub fn to_view(&self) -> StagedActorView {
        StagedActorView {
            entity: self.entity,
            stunt_model: self.stunt_model.clone(),
            clip: self.clip.clone(),
            generation: self.generation,
            start_tick: self.start_tick,
            elapsed_playback_ticks: self.elapsed_playback_ticks,
            duration_ticks: self.duration_ticks,
            looping: self.looping,
            paused: self.paused,
        }
    }
}

/// (v15) The actor staging record owned by the conversation (ADR-0033).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogueStaging {
    /// Conversation identity.
    pub conversation: ConversationId,
    /// Deterministically ordered actor staging states (sorted by `EntityId`).
    pub actors: Vec<StagedActor>,
}

impl DialogueStaging {
    /// Look up the staging state of `entity`.
    #[must_use]
    pub fn actor(&self, entity: EntityId) -> Option<&StagedActor> {
        self.actors.iter().find(|a| a.entity == entity)
    }

    /// Look up mutable staging state of `entity`.
    pub fn actor_mut(&mut self, entity: EntityId) -> Option<&mut StagedActor> {
        self.actors.iter_mut().find(|a| a.entity == entity)
    }

    /// Whether `entity` is currently owned by staging.
    #[must_use]
    pub fn is_staged(&self, entity: EntityId) -> bool {
        self.actors.iter().any(|a| a.entity == entity)
    }

    /// Advances the clip of every actor by one tick.
    pub fn step(&mut self) {
        for a in &mut self.actors {
            if a.clip.is_some() {
                a.elapsed_playback_ticks += 1;
                if !a.looping {
                    a.elapsed_playback_ticks = a.elapsed_playback_ticks.min(a.duration_ticks);
                }
            }
        }
    }

    /// Remove an actor (e.g. destroyed entity).
    pub fn remove_actor(&mut self, entity: EntityId) {
        self.actors.retain(|a| a.entity != entity);
    }

    /// Convert to protocol view.
    #[must_use]
    pub fn to_view(&self) -> DialogueStagingView {
        DialogueStagingView {
            conversation: self.conversation,
            actors: self.actors.iter().map(StagedActor::to_view).collect(),
        }
    }
}

/// (v15) Active camera directive with playback timing state (ADR-0033).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveCamera {
    /// The conversation identity.
    pub conversation: ConversationId,
    /// The conversation node that originated the active shot.
    pub node: DialogueNodeId,
    /// The directive shot parameters.
    pub shot: CameraShot,
    /// Tick when the shot was issued.
    pub start_tick: Tick,
    /// Playback ticks elapsed for this shot; a script's pause of the
    /// conversation does not hold them (ADR-0018 amendment 53).
    pub elapsed_playback_ticks: u64,
    /// True while the conversation is paused; the flight goes on.
    pub paused: bool,
}

impl ActiveCamera {
    /// Advances the playback by one tick.
    pub fn step(&mut self) {
        self.elapsed_playback_ticks += 1;
    }

    /// Convert to protocol view.
    #[must_use]
    pub fn to_view(&self) -> ActiveCameraView {
        ActiveCameraView {
            conversation: self.conversation,
            node: self.node,
            shot: self.shot.clone(),
            start_tick: self.start_tick,
            elapsed_playback_ticks: self.elapsed_playback_ticks,
            paused: self.paused,
        }
    }
}

impl Conversation {
    /// The offered replies as the protocol shows them. `records` is
    /// [`DialogueState::reply_records`].
    #[must_use]
    pub fn reply_views(
        &self,
        library: &DialogueLibrary,
        records: &BTreeMap<String, ReplyRecord>,
    ) -> Vec<ReplyView> {
        let dlg = library.get(&self.dialogue);
        let record = records.get(&self.dialogue);
        self.offered
            .iter()
            .enumerate()
            .map(|(i, r)| ReplyView {
                index: u32::try_from(i).unwrap_or(u32::MAX),
                reply: *r,
                text: dlg
                    .and_then(|d| d.reply_text(*r as usize))
                    .unwrap_or_default(),
                exhausted: dlg.zip(record).is_some_and(|(d, rec)| {
                    rec.exhausted_now(d, *r, &self.offered, &self.entry_path, &self.stale)
                }),
            })
            .collect()
    }
}

/// What the player has done in one conversation file (ADR-0046): the record
/// behind [`ReplyView::exhausted`]. It decides nothing in the game.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplyRecord {
    /// The replies taken (indices into the file's reply list).
    pub chosen: BTreeSet<u32>,
    /// The entries reached, each with the replies offered on its last visit
    /// (a reply a condition has since hidden no longer counts).
    pub offered: BTreeMap<u32, Vec<u32>>,
    /// The entries actually reached through each reply. An empty set means the
    /// reply ended the conversation. A missing key means an older save only
    /// recorded that the reply was chosen.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    destinations: BTreeMap<u32, BTreeSet<u32>>,
    /// (ADR-0046 amendment 2) The last pick of each reply whose links have
    /// conditions: where it went and what its conditions read. Left out
    /// while empty.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub picks: BTreeMap<u32, LastPick>,
}

/// The last time a reply with link conditions was taken (ADR-0046
/// amendment 2).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastPick {
    /// The entry it opened; `None` when it ended the conversation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<u32>,
    /// The getters its conditions called, with their answers; `None` when
    /// the conditions did something that cannot be called again, so the
    /// pick cannot be checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reads: Option<Vec<ReadCall>>,
}

impl ReplyRecord {
    /// [`Self::exhausted_now`] with no reply known to be stale.
    #[must_use]
    pub fn exhausted(
        &self,
        dialogue: &LoadedDialogue,
        reply: u32,
        on_screen: &[u32],
        entry_path: &[u32],
    ) -> bool {
        self.exhausted_now(dialogue, reply, on_screen, entry_path, &BTreeSet::new())
    }

    /// `reply` has been taken, and so has every reply this record knows
    /// further down its branch. A reply in `on_screen` other than `reply`
    /// itself does not count. Returning to an entry on `entry_path` also ends
    /// the walk there, so other topics in an earlier menu do not count.
    ///
    /// A reply with a checkable pick follows only the entry it last opened;
    /// one whose pick could not be recorded follows every entry it reached.
    /// A reply in `stale` may open somewhere new, so it is never spent, and
    /// neither is a branch that reaches it.
    #[must_use]
    pub fn exhausted_now(
        &self,
        dialogue: &LoadedDialogue,
        reply: u32,
        on_screen: &[u32],
        entry_path: &[u32],
        stale: &BTreeSet<u32>,
    ) -> bool {
        let mut walked = BTreeSet::new();
        let mut stack = vec![reply];
        while let Some(r) = stack.pop() {
            if !walked.insert(r) {
                continue;
            }
            if !self.chosen.contains(&r) || stale.contains(&r) {
                return false;
            }
            let last = self
                .picks
                .get(&r)
                .filter(|p| p.reads.is_some())
                .map(|p| p.entry);
            let destinations = self.destinations.get(&r);
            let replies = dialogue
                .reply_links(r as usize)
                .iter()
                .filter_map(|link| link.index)
                .filter(|e| {
                    !entry_path.contains(e)
                        && match last {
                            Some(last) => last == Some(*e),
                            None => destinations.is_none_or(|set| set.contains(e)),
                        }
                })
                .filter_map(|e| self.offered.get(&e))
                .flatten();
            stack.extend(replies.filter(|next| !on_screen.contains(next)));
        }
        true
    }
}

/// A request to start a conversation, made during a tick and handled in its
/// dialogue phase (transient).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartRequest {
    /// The DLG resref (lowercase, loaded).
    pub dialogue: String,
    /// The owner.
    pub owner: ScriptObject,
    /// The listener.
    pub listener: Option<EntityId>,
    /// What asked.
    pub source: DialogueStartSource,
}

/// The situation of a creature's dialogue hook while it runs: who addressed
/// it and with which conversation, read by `BeginConversation` and
/// `GetLastSpeaker` (transient).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogHook {
    /// The hook's owner.
    pub owner: ScriptObject,
    /// The object whose `ActionStartConversation` fired it.
    pub speaker: ScriptObject,
    /// The resref that action named (empty: none).
    pub dialogue: String,
    /// (ADR-0047 amendment 2) A player's click on the hook's owner addressed
    /// it: `GetLastHostileActor` of the speaker answers no one while it runs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_player: bool,
}

/// The dialogue state of a world (save-relevant, ADR-0018 decision 1).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogueState {
    /// The conversation in progress.
    pub active: Option<Conversation>,
    /// A start requested in this tick (transient).
    pub pending: Option<StartRequest>,
    /// The dialogue hook running now (transient).
    pub hook: Option<DialogHook>,
    /// The owner whose end-of-dialogue hook runs now (transient):
    /// `BeginConversation` of theirs opens nothing (ADR-0018 amendment 40).
    #[serde(skip)]
    pub(crate) ending: Option<ScriptObject>,
    /// The last conversation id handed out.
    pub last_conversation: u64,
    /// The last node id handed out.
    pub last_node: u64,
    /// `SetCustomToken` values by number.
    pub custom_tokens: BTreeMap<i32, String>,
    /// The resref of the last conversation started (`GetLastConversation`).
    pub last_dialogue: String,
    /// Entities whose facing a conversation does not turn
    /// (`SetLockOrientationInDialog`).
    pub lock_orientation: BTreeSet<EntityId>,
    /// Entities whose head does not follow the speaker
    /// (`SetLockHeadFollowInDialog`; presentation, stored only).
    pub lock_head_follow: BTreeSet<EntityId>,
    /// (ADR-0018 amendment 6) The facings of a conversation that ended, kept
    /// for a conversation its end may start (taken by the next start, else
    /// turned back at `carried_until`); left out of a save while empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carried_facing: Vec<FacingRestore>,
    /// (ADR-0018 amendment 6) The tick from which those facings are turned
    /// back if no conversation has taken them. Left out of a save while unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried_until: Option<Tick>,
    /// (ADR-0046) The replies taken and offered so far, by DLG resref, for the
    /// whole game. Left out of a save while empty.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub reply_records: BTreeMap<String, ReplyRecord>,
    /// The latest bound parameter tuple (KotOR II DLG fields `Param1`.. and
    /// `ActionParam1`..; `GetScriptParameter`, `GetScriptStringParameter`).
    /// Replaced at every dialogue binding and kept across
    /// nested script calls and later ordinary calls. Left out of a save while
    /// it is the default (all zero, empty string).
    #[serde(default, skip_serializing_if = "ScriptCallParams::is_default")]
    pub bound_params: ScriptCallParams,
}

/// The parameters one dialogue script binding hands over (KotOR II DLG
/// fields). The default (all zero, empty string) is what a script reads
/// before any binding.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptCallParams {
    /// `GetScriptParameter(1..=5)`.
    pub ints: [i32; 5],
    /// `GetScriptStringParameter()`.
    pub text: String,
}

impl ScriptCallParams {
    /// Whether this is the all-default tuple.
    #[must_use]
    pub fn is_default(&self) -> bool {
        self.ints == [0; 5] && self.text.is_empty()
    }

    /// `GetScriptParameter(n)`: the n-th integer (1 is the first); 0 when `n`
    /// is outside 1..=5.
    #[must_use]
    pub fn int(&self, n: i32) -> i32 {
        usize::try_from(n)
            .ok()
            .and_then(|n| n.checked_sub(1))
            .and_then(|i| self.ints.get(i))
            .copied()
            .unwrap_or(0)
    }
}

impl DialogueState {
    /// The custom tokens as protocol values, by number.
    #[must_use]
    pub fn tokens(&self) -> Vec<TokenValue> {
        self.custom_tokens
            .iter()
            .map(|(n, v)| TokenValue {
                number: *n,
                value: v.clone(),
            })
            .collect()
    }

    /// Nothing transient is left (true between ticks).
    #[must_use]
    pub fn is_settled(&self) -> bool {
        self.pending.is_none()
            && self.hook.is_none()
            && self.active.as_ref().is_none_or(|c| c.input.is_none())
    }
}

/// Counters of the dialogue runtime (tooling; not hashed).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DialogueStats {
    /// Conversations started, by source (`action`, `begin`, `begin_hook`).
    pub started: BTreeMap<String, u64>,
    /// Start requests refused, by reason.
    pub refused: BTreeMap<String, u64>,
    /// Conversations ended, by reason.
    pub ended: BTreeMap<String, u64>,
    /// Entries entered.
    pub nodes: u64,
    /// Entries by timing source.
    pub timing: BTreeMap<String, u64>,
    /// Replies taken by command.
    pub replies_chosen: u64,
    /// Replies taken automatically.
    pub replies_automatic: u64,
    /// Condition runs.
    pub conditions: u64,
    /// Conditions that counted as false without returning a value, by
    /// failure.
    pub conditions_failed: BTreeMap<String, u64>,
    /// Node scripts run (entries and replies).
    pub node_scripts: u64,
    /// End and abort scripts run.
    pub end_scripts: u64,
    /// Scripts a conversation names that are not loaded, by role.
    pub scripts_missing: BTreeMap<String, u64>,
    /// Journal updates from nodes.
    pub quest_updates: u64,
    /// Nodes with plot XP (`PlotIndex` >= 0) entered.
    pub plot_xp_nodes: u64,
    /// (ADR-0018 amendment 8) Experience paid by those nodes.
    #[serde(default)]
    pub plot_xp_paid: i64,
    /// (ADR-0018 amendment 10) Experience paid by journal entries reached.
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub journal_xp_paid: i64,
    /// (ADR-0018 amendment 8) Plot nodes whose `PlotIndex` is no row of
    /// `plot.2da` with a number.
    #[serde(default)]
    pub plot_xp_unknown: u64,
    /// Speakers or listeners named by a tag that matches no object (the
    /// owner, or the conversation's listener, was used).
    pub participants_unresolved: u64,
    /// Skips applied.
    pub skips: u64,
    /// (ADR-0018 amendment 2; not saved, so older saves still
    /// restore) Skips and replies accepted in phase 1 that a pause taking
    /// effect later in the same tick (phase 2) kept from acting in phase 6.
    #[serde(skip)]
    pub inputs_dropped_paused: u64,
    /// Pause and resume actions that found no conversation.
    pub pause_without_conversation: u64,
    /// `SetDialogPlaceableCamera` outside a conversation.
    pub camera_without_conversation: u64,
    /// (ADR-0031) Node animations started from AnimList.
    #[serde(default)]
    pub node_animations: u64,
    /// (ADR-0031) Unknown node animation IDs from AnimList.
    #[serde(default)]
    pub node_animations_unknown: BTreeMap<u32, u64>,
    /// (v15, ADR-0033) Stunt model missing or unreadable when establishing bindings.
    #[serde(default)]
    pub stunt_sources_missing: u64,
    /// (v15, ADR-0033) Stunt clip requested in AnimList not found in valid stunt source.
    #[serde(default)]
    pub stunt_clips_missing: u64,
    /// (v15, ADR-0033) Stunt participant tag unresolved or target entity not found.
    #[serde(default)]
    pub stunt_retarget_missing: u64,
    /// (v15, ADR-0033) Duplicate stunt binding to the same entity.
    #[serde(default)]
    pub stunt_duplicate_bindings: u64,
    /// Entries entered whose `WaitFlags` has a bit outside the known
    /// ones (1, 2, 8 and 16), which nothing reads. Not written while 0.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub wait_flags_unread: u64,
    /// (ADR-0018 amendment 22, provisional) Starting links passed over
    /// because their entry's `Speaker` tag matches no object. Not written
    /// while 0.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub starts_without_speaker: u64,
    /// (ADR-0018 amendment 44; not saved) What the gates of a scripted
    /// start did: `cleared_queue`, `party_down`, `delayed_while_talking`;
    /// and `stripped`, the queued actions a conversation took from
    /// hostile creatures (amendment 46).
    #[serde(skip)]
    pub start_gates: BTreeMap<String, u64>,
}

/// Left out of the save while 0, so saves written before the field still
/// restore to the same bytes.
fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}

/// Left out of the save while 0, so saves written before the field still
/// restore to the same bytes.
fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}
