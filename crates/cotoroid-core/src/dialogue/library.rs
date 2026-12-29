// SPDX-License-Identifier: GPL-3.0-or-later

//! The conversations of a loaded module (ADR-0018 decision 2).
//!
//! At module load every conversation the module's objects can start is read
//! once, with its scripts and the lengths of its voice-over files:
//!
//! 1. the `Conversation` field of every object (template, then GIT
//!    instance);
//! 2. every string constant (`CONSTS`) of a loaded script that names a DLG
//!    in the resource stack (scripts pass resrefs to
//!    `ActionStartConversation` and `BeginConversation` as literals);
//! 3. the scripts each conversation names (conditions, node scripts, end
//!    and abort scripts) are loaded, and step 2 repeats over them, until no
//!    new conversation is found (at most [`MAX_DIALOGUES`]).
//!
//! The order is fixed (names in byte order), so two loads of the same
//! content build the same library.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::sync::Arc;

use cotoroid_formats::dlg::{Dlg, DlgLink, DlgNode};
use cotoroid_formats::ncs::Operands;
use cotoroid_formats::wav::WavInfo;
use cotoroid_ncs::vm::Program;
use cotoroid_protocol::{DialogueKind, DialogueText, EntityId};
use cotoroid_resources::ResourceType;
use sha2::{Digest, Sha256};

use super::MAX_DIALOGUES;
use super::cameras::{WAIT_ANIM_FINISH, camera_animation_name};
use super::text::{TalkTable, blank_reference, only_notes};
use crate::script::animation::{ModelAnimations, scaled_ticks};

/// Where a node's voice-over came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceField {
    /// The node's `Sound` field (when populated it is the one name).
    Sound,
    /// The node's `VO_ResRef` field (only when `Sound` is empty).
    VoResRef,
}

/// The voice-over of one entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryAudio {
    /// The selected resref (lowercase).
    pub resref: String,
    /// The WAV's length in milliseconds, from its header.
    pub ms: u64,
    /// Which field named it.
    pub field: VoiceField,
}

/// One loaded conversation.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedDialogue {
    /// Entries that asked for an alien-race voice while
    /// `alienvo.2da` or `emotion.2da` was missing or unreadable; they keep the
    /// authored voice.
    pub alien_voice_tables_missing: usize,
    /// The resref (lowercase).
    pub name: String,
    /// SHA-256 of the bytes (lowercase hex).
    pub digest: String,
    /// The typed view.
    pub dlg: Dlg,
    /// Per entry: its voice-over, when one resolves to a WAV with a length.
    pub audio: Vec<Option<EntryAudio>>,
    /// The animations of the root `CameraModel`, when the conversation names
    /// one and the stack holds it (ADR-0029 amendment 1).
    pub camera_animations: Option<Arc<ModelAnimations>>,
    /// (v15) The animation metadata of stunt models named by `StuntList` (ADR-0033).
    pub stunt_animations: BTreeMap<String, Arc<ModelAnimations>>,
    /// (v15, ADR-0033) SHA-256 digests covering the resolved animation source chain of each stunt model.
    pub stunt_digests: BTreeMap<String, String>,
    /// (ADR-0033 amendment 2) Per stunt model whose own MDL was read: its own
    /// clips when every one keys the `cutscenedummy` in area space, else
    /// empty (`cotoroid_formats::mdl::stunt_area_clips`). Derived from the
    /// model bytes that `stunt_digests` already covers, so the content
    /// fingerprint is unchanged.
    pub stunt_area_space: BTreeMap<String, BTreeSet<String>>,
}

/// The text reference of a node.
/// The text of a node. A blank embedded string is no text: K1CP's editor
/// stores an empty substring where the original files store none, and the two read the same.
pub(super) fn node_text(node: &DlgNode) -> DialogueText {
    node.text
        .as_ref()
        .map_or_else(DialogueText::default, |t| DialogueText {
            strref: t.strref,
            embedded: t.substrings.iter().any(|s| !s.text.trim().is_empty()),
        })
}

/// Whether a node shows the player no words: it has no text, its text is
/// all writers' notes that `talk` hides (ADR-0018 amendment 48), or it names
/// an entry that `talk` leaves blank (amendment 54).
pub(super) fn wordless(node: &DlgNode, talk: Option<&TalkTable>) -> bool {
    node_text(node).is_empty()
        || only_notes(talk, node.text.as_ref())
        || blank_reference(talk, node.text.as_ref())
}

/// Whether a node frames a shot of the conversation screen: a placed camera
/// (`CameraAngle` 6), a camera animation, or a screen fade (`FadeType` 1-4).
/// A bark has none of these (ADR-0018 amendment 28).
fn stages_a_shot(node: &DlgNode) -> bool {
    !super::cameras::is_dynamic_framing(node.camera_angle.unwrap_or(0), node.camera_animation)
        || node.fade_type.is_some_and(|f| (1..=4).contains(&f))
}

/// A non-empty resref field, lowercase.
fn resref(r: Option<&cotoroid_formats::gff::ResRef>) -> Option<String> {
    r.map(|r| r.as_str().trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
}

/// The one name a node's line goes by: `Sound` when it is
/// populated, otherwise `VO_ResRef`. The LIP lookup and the voice (WAV) lookup
/// both use it, and neither falls back to the other field once `Sound` is
/// populated, so a populated `Sound` with no WAV leaves the line unvoiced even
/// when `VO_ResRef` has one. Lowercase.
#[must_use]
pub fn voice_name(node: &DlgNode) -> Option<String> {
    resref(node.sound.as_ref()).or_else(|| resref(node.vo_resref.as_ref()))
}

/// The lip sync resrefs of a dialogue node: the node's one name
/// ([`voice_name`]), so none or one entry.
#[must_use]
pub fn lip_candidates(node: &DlgNode) -> Vec<String> {
    voice_name(node).into_iter().collect()
}

impl LoadedDialogue {
    /// Entry `i`.
    #[must_use]
    pub fn entry(&self, i: usize) -> Option<&DlgNode> {
        self.dlg.entries.get(i)
    }

    /// Whether entry `i` is marked `NodeUnskippable` (KotOR II; non-zero):
    /// its line cannot be skipped even in a skippable conversation.
    #[must_use]
    pub fn entry_unskippable(&self, i: usize) -> bool {
        self.entry(i)
            .and_then(|n| n.node_unskippable)
            .is_some_and(|v| v != 0)
    }

    /// Reply `i`.
    #[must_use]
    pub fn reply(&self, i: usize) -> Option<&DlgNode> {
        self.dlg.replies.get(i)
    }

    /// The text of entry `i`.
    #[must_use]
    pub fn entry_text(&self, i: usize) -> Option<DialogueText> {
        self.entry(i).map(node_text)
    }

    /// The candidate lip sync resrefs of entry `i`.
    #[must_use]
    pub fn lip_candidates(&self, i: usize) -> Vec<String> {
        self.entry(i).map_or_else(Vec::new, lip_candidates)
    }

    /// The text of reply `i`.
    #[must_use]
    pub fn reply_text(&self, i: usize) -> Option<DialogueText> {
        self.reply(i).map(node_text)
    }

    /// Whether reply `i` stores an embedded string with nothing in it and no talk-table
    /// reference: K1CP's editor writes one for a wordless reply.
    #[must_use]
    pub fn reply_has_blank_string(&self, i: usize) -> bool {
        self.reply(i)
            .and_then(|n| n.text.as_ref())
            .is_some_and(|t| t.strref.is_none() && !t.substrings.is_empty())
            && self.reply_text(i).is_some_and(|t| t.is_empty())
    }

    /// The starting links.
    #[must_use]
    pub fn starting(&self) -> &[DlgLink] {
        &self.dlg.starting
    }

    /// The reply links of entry `i` (an entry's `RepliesList`).
    #[must_use]
    pub fn entry_links(&self, i: usize) -> &[DlgLink] {
        self.entry(i)
            .and_then(|n| n.reply_links.as_deref())
            .unwrap_or(&[])
    }

    /// The entry links of reply `i` (a reply's `EntriesList`).
    #[must_use]
    pub fn reply_links(&self, i: usize) -> &[DlgLink] {
        self.reply(i)
            .and_then(|n| n.entry_links.as_deref())
            .unwrap_or(&[])
    }

    /// The root `EndConversation` script.
    #[must_use]
    pub fn end_script(&self) -> Option<String> {
        resref(self.dlg.header.end_conversation.as_ref())
    }

    /// The root `EndConverAbort` script.
    #[must_use]
    pub fn abort_script(&self) -> Option<String> {
        resref(self.dlg.header.end_conver_abort.as_ref())
    }

    /// The root `ComputerType`: the row of `comptypes.2da` a computer terminal
    /// conversation names (absent: 0, the standard terminal).
    #[must_use]
    pub fn computer_type(&self) -> u8 {
        self.dlg.header.computer_type.unwrap_or(0)
    }

    /// The root `Skippable` flag (absent: skippable).
    #[must_use]
    pub fn skippable(&self) -> bool {
        self.dlg.header.skippable.is_none_or(|s| s != 0)
    }

    /// The length in ticks of the camera animation entry `node` waits for:
    /// the conversation has a camera model, the node's `WaitFlags` has
    /// [`WAIT_ANIM_FINISH`], its `CameraAnimation` names an animation the
    /// model has (reone `Conversation::scheduleEndOfEntry`). `None` means the
    /// ordinary rules time the line.
    #[must_use]
    pub fn camera_animation_ticks(&self, node: &DlgNode) -> Option<u64> {
        if node.wait_flags.unwrap_or(0) & WAIT_ANIM_FINISH == 0 {
            return None;
        }
        self.camera_clip_ticks(node.camera_animation?)
    }

    /// The length in ticks of the camera model's clip for a `CameraAnimation`
    /// id, when the model has it.
    #[must_use]
    pub fn camera_clip_ticks(&self, id: u16) -> Option<u64> {
        let name = camera_animation_name(id)?;
        let seconds = self.camera_animations.as_deref()?.length(&name)?;
        Some(scaled_ticks(seconds, 1000).max(1))
    }

    /// The root `CameraModel`, lowercase.
    #[must_use]
    pub fn camera_model(&self) -> Option<String> {
        resref(self.dlg.header.camera_model.as_ref())
    }

    /// (v15) Whether this conversation is marked as an animated cutscene.
    #[must_use]
    pub fn is_animated_cut(&self) -> bool {
        self.dlg.header.animated_cut.is_some_and(|a| a != 0)
    }

    /// (ADR-0033 amendments 1 and 2) Whether the conversation stages its
    /// `StuntList` participants: it is an animated cutscene, or it names a
    /// camera model (its camera and stunt clips share the area's frame), or
    /// every stunt model it names has its clips in area space (K1CP's death
    /// clip in a conversation with neither).
    #[must_use]
    pub fn stages_actors(&self) -> bool {
        self.dlg.stages_stunt_actors_with(|m| {
            self.stunt_area_space
                .get(m)
                .is_some_and(|clips| !clips.is_empty())
        })
    }

    /// (ADR-0033 amendment 2) Whether `clip` of stunt model `stunt_model`
    /// plays as a stunt clip on a staged actor. In a conversation marked an
    /// animated cutscene or naming a camera model, any clip the stunt model
    /// resolves does (its supermodel's included, as before). In one staged
    /// only by its area-space stunt models, only those models' own area-space
    /// clips do: an ordinary clip the line names (a supermodel's `prone`,
    /// which keys no area place) plays on the actor's own model instead
    /// ([`Self::plays_own_clip`]).
    #[must_use]
    pub fn plays_stunt_clip(&self, stunt_model: &str, clip: &str) -> bool {
        self.dlg.header.stages_stunt_actors()
            || self
                .stunt_area_space
                .get(stunt_model)
                .is_some_and(|clips| clips.contains(clip))
    }

    /// (ADR-0033 amendment 2) Whether a staged actor plays `clip` on its own
    /// model, in its own place, as an actor of an unstaged conversation does:
    /// in a conversation staged only by its area-space stunt models, every
    /// clip that is not one of those models' own area-space clips. Saul
    /// Karath's death lines name `prone` for him on every line; dropped, the
    /// frontend ended his script's prone loop at the next line and he stood
    /// up until the death clip. A conversation marked an animated
    /// cutscene or naming a camera model never does.
    #[must_use]
    pub fn plays_own_clip(&self, stunt_model: &str, clip: &str) -> bool {
        !self.dlg.header.stages_stunt_actors() && !self.plays_stunt_clip(stunt_model, clip)
    }

    /// (v22) Whether this conversation hides its participants' held items
    /// (`UnequipItems`, ADR-0039). Absent counts as off.
    #[must_use]
    pub fn unequips_held_items(&self) -> bool {
        self.dlg.header.unequip_items.is_some_and(|a| a != 0)
    }

    /// (v22) Whether this conversation hides its participants' head gear
    /// (`UnequipHItem`, ADR-0039). Absent counts as off.
    #[must_use]
    pub fn unequips_head_gear(&self) -> bool {
        self.dlg.header.unequip_h_item.is_some_and(|a| a != 0)
    }

    /// (v15) Stunt animation metadata for `stunt_model` (lowercase resref).
    #[must_use]
    pub fn stunt_animations(&self, stunt_model: &str) -> Option<&ModelAnimations> {
        self.stunt_animations.get(stunt_model).map(Arc::as_ref)
    }

    /// Whether entry `i` is a bark: it has exactly one reply link, and that
    /// reply has no text and no onward entries (the KotOR.js
    /// `isBarkDialog` shape, read from the links as stored). Cotoroid also
    /// takes a one-liner padded with empty nodes (ADR-0018 amendment 20):
    /// after the line, every node has no text and one unconditioned link,
    /// until a node with none ends it. A companion's "enemies are near" line
    /// has that shape. The padding needs a line to pad: an opening with no
    /// text and no voice is a scripted cutscene, not a one-liner (ADR-0018
    /// amendment 24), and plays as a conversation. Nor is a padded
    /// chain whose line or padding asks for a placed camera, a camera
    /// animation or a screen fade: that is a shot of the conversation
    /// screen, such as the turn-back line of a gate whose last node sends
    /// the party back (ADR-0018 amendment 28).
    #[must_use]
    pub fn is_bark_entry(&self, i: usize, talk: Option<&TalkTable>) -> bool {
        /// Longest padding followed; a longer or looping chain is no bark.
        const MAX_PADDING: usize = 8;
        let opening_has_line = self
            .entry(i)
            .is_some_and(|n| !wordless(n, talk) || voice_name(n).is_some());
        // A padded chain that frames a shot is a scene (amendment 28).
        let mut shot = self.entry(i).is_some_and(stages_a_shot);
        let mut links = self.entry_links(i);
        let mut on_reply = true;
        for hop in 0..MAX_PADDING {
            let [only] = links else {
                return false;
            };
            // The first hop is the KotOR.js shape as it stands; past it, a
            // conditioned link could branch, so the padding takes none.
            if hop > 0 && Self::is_conditioned(only) {
                return false;
            }
            let Some(n) = only.index.and_then(|n| usize::try_from(n).ok()) else {
                return false;
            };
            let (node, next) = if on_reply {
                (self.reply(n), self.reply_links(n))
            } else {
                (self.entry(n), self.entry_links(n))
            };
            if !node.is_some_and(|n| wordless(n, talk)) {
                return false;
            }
            shot |= node.is_some_and(stages_a_shot);
            if next.is_empty() {
                // The first hop is the KotOR.js shape, a bark whatever its
                // camera; padding that frames a shot is no bark.
                return hop == 0 || !shot;
            }
            if !opening_has_line {
                return false;
            }
            links = next;
            on_reply = !on_reply;
        }
        false
    }

    /// The conversation's kind when it starts at entry `i`: a bark by the
    /// entry's shape, else by the root `ConversationType` (1 is a computer,
    /// every other value cinematic).
    #[must_use]
    pub fn kind_at(&self, i: usize, talk: Option<&TalkTable>) -> DialogueKind {
        if self.is_bark_entry(i, talk) {
            DialogueKind::Bark
        } else if self.dlg.header.conversation_type == Some(1) {
            DialogueKind::Computer
        } else {
            DialogueKind::Cinematic
        }
    }

    /// The node's script resref.
    #[must_use]
    pub fn node_script(node: &DlgNode) -> Option<String> {
        resref(node.script.as_ref())
    }

    /// A link's condition resref.
    #[must_use]
    pub fn link_condition(link: &DlgLink) -> Option<String> {
        resref(link.active.as_ref())
    }

    /// A node's second script resref (KotOR II `Script2`).
    #[must_use]
    pub fn node_script2(node: &DlgNode) -> Option<String> {
        resref(node.script2.as_ref())
    }

    /// A link's second condition resref (KotOR II `Active2`).
    #[must_use]
    pub fn link_condition2(link: &DlgLink) -> Option<String> {
        resref(link.active2.as_ref())
    }

    /// Whether the link names a condition of either kind.
    #[must_use]
    pub fn is_conditioned(link: &DlgLink) -> bool {
        Self::link_condition(link).is_some() || Self::link_condition2(link).is_some()
    }

    /// Every script the conversation names, sorted, without duplicates.
    #[must_use]
    pub fn scripts(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        out.extend(self.end_script());
        out.extend(self.abort_script());
        for link in &self.dlg.starting {
            out.extend(Self::link_condition(link));
            out.extend(Self::link_condition2(link));
        }
        for node in self.dlg.entries.iter().chain(&self.dlg.replies) {
            out.extend(Self::node_script(node));
            out.extend(Self::node_script2(node));
            for link in node
                .reply_links
                .iter()
                .flatten()
                .chain(node.entry_links.iter().flatten())
            {
                out.extend(Self::link_condition(link));
                out.extend(Self::link_condition2(link));
            }
        }
        out
    }
}

/// What building the library found (counts and resref names only).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DialogueLoadReport {
    /// Conversations named by objects' `Conversation` fields (distinct).
    pub named_by_objects: Vec<String>,
    /// Conversations found as string constants of loaded scripts (and not
    /// named by an object).
    pub named_by_scripts: Vec<String>,
    /// Conversations loaded.
    pub loaded: usize,
    /// Named conversations not in the stack.
    pub missing: Vec<String>,
    /// Conversations that did not parse.
    pub unreadable: Vec<String>,
    /// Scripts the conversations name (distinct).
    pub scripts_named: usize,
    /// Of those, loaded (already loaded for hooks, or loaded now).
    pub scripts_loaded: usize,
    /// Named but not in the stack.
    pub scripts_missing: Vec<String>,
    /// In the stack but not decodable.
    pub scripts_unreadable: Vec<String>,
    /// Entries with a voice-over WAV that has a length.
    pub entries_voiced: usize,
    /// Entries naming a voice-over (`Sound` or `VO_ResRef`) that does not
    /// resolve to a WAV with a length.
    pub entries_voice_missing: usize,
    /// Entries that asked for an alien-race voice while its tables were
    /// missing (they keep the authored voice).
    pub alien_voice_tables_missing: usize,
    /// Entries in all loaded conversations.
    pub entries: usize,
    /// Static cameras by `CameraID`.
    pub cameras: usize,
    /// The closure stopped at [`MAX_DIALOGUES`].
    pub truncated: bool,
}

/// The conversations of a world, shared by its clones.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DialogueLibrary {
    dialogues: BTreeMap<String, Arc<LoadedDialogue>>,
    /// The area's static cameras by their `CameraID`.
    cameras: BTreeMap<i32, EntityId>,
}

impl DialogueLibrary {
    /// A library of the given conversations (tests and tools).
    #[must_use]
    pub fn new(
        dialogues: impl IntoIterator<Item = LoadedDialogue>,
        cameras: BTreeMap<i32, EntityId>,
    ) -> Self {
        Self {
            dialogues: dialogues
                .into_iter()
                .map(|d| (d.name.clone(), Arc::new(d)))
                .collect(),
            cameras,
        }
    }

    /// A conversation by resref (lowercase).
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Arc<LoadedDialogue>> {
        self.dialogues.get(name)
    }

    /// Every conversation, by resref.
    #[must_use]
    pub fn dialogues(&self) -> &BTreeMap<String, Arc<LoadedDialogue>> {
        &self.dialogues
    }

    /// The static cameras by `CameraID` (a Cotoroid save records them;
    /// ADR-0031).
    #[must_use]
    pub fn cameras(&self) -> &BTreeMap<i32, EntityId> {
        &self.cameras
    }

    /// The static camera with this `CameraID`.
    #[must_use]
    pub fn camera(&self, id: i32) -> Option<EntityId> {
        self.cameras.get(&id).copied()
    }

    /// Adds `name` from `from` and the conversations of `from` its scripts
    /// name, closed over those (a party member's conversations). A
    /// conversation this library has stays. Returns how many were added.
    pub(crate) fn adopt_closure(
        &mut self,
        from: &Self,
        name: &str,
        program: &dyn Fn(&str) -> Option<Arc<Program>>,
    ) -> usize {
        let mut added = 0;
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut todo = vec![name.to_owned()];
        while let Some(next) = todo.pop() {
            if !seen.insert(next.clone()) {
                continue;
            }
            let Some(d) = from.dialogues.get(&next) else {
                continue;
            };
            for script in d.scripts() {
                if let Some(p) = program(&script) {
                    todo.extend(
                        constants(&p)
                            .into_iter()
                            .filter(|c| from.dialogues.contains_key(c)),
                    );
                }
            }
            if let std::collections::btree_map::Entry::Vacant(e) = self.dialogues.entry(next) {
                e.insert(d.clone());
                added += 1;
            }
        }
        added
    }

    /// Adds every conversation of `from` this library does not have (a spawn
    /// kit's). Returns how many were added.
    pub(crate) fn adopt_all(&mut self, from: &Self) -> usize {
        let mut added = 0;
        for (name, d) in &from.dialogues {
            if !self.dialogues.contains_key(name) {
                self.dialogues.insert(name.clone(), d.clone());
                added += 1;
            }
        }
        added
    }
}

/// Lowercase hex SHA-256.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

/// The voice a generic alien-race line goes by, or `None`
/// when the node asks for none or the tables give no name.
///
/// A positive `AlienRaceNode` picks the row of `alienvo.2da`; otherwise a
/// positive header `AlienRaceOwner` gives the row for an entry with a blank
/// `Speaker`. The node's `Emotion` row of `emotion.2da` has a `LABEL` naming
/// the column of `alienvo.2da`; a non-empty cell is the voice resource.
fn alien_voice(
    node: &DlgNode,
    owner_race: i32,
    alienvo: &cotoroid_formats::twoda::TwoDa,
    emotion: &cotoroid_formats::twoda::TwoDa,
) -> Option<String> {
    let race = alien_race(node, owner_race)?;
    let row = usize::try_from(node.emotion.unwrap_or(0)).ok()?;
    let label = emotion.cell_by_name(row, "LABEL")?.trim();
    let cell = alienvo
        .cell_by_name(usize::try_from(race).ok()?, label)?
        .trim();
    (!cell.is_empty() && cell != "****").then(|| cell.to_ascii_lowercase())
}

/// The alien race row a node asks for: its own positive
/// `AlienRaceNode`, else the header's positive `AlienRaceOwner` when its
/// `Speaker` is blank.
fn alien_race(node: &DlgNode, owner_race: i32) -> Option<i32> {
    let own = node.alien_race_node.unwrap_or(0);
    if own > 0 {
        return Some(own);
    }
    let blank = node.speaker.as_deref().is_none_or(|s| s.trim().is_empty());
    (owner_race > 0 && blank).then_some(owner_race)
}

/// Puts the alien-race voice of each entry that asks for one in place of its
/// authored `Sound`/`VO_ResRef`, so the voice, the lip sync and every other
/// reader see one name. Entries whose lookup gives no name
/// keep the authored voice. The tables are read only when some entry asks.
/// Returns how many entries asked while a table was missing or unreadable.
fn apply_alien_voices(dlg: &mut Dlg, read_2da: &mut dyn FnMut(&str) -> Option<Vec<u8>>) -> usize {
    let owner_race = dlg.header.alien_race_owner.unwrap_or(0);
    if !dlg
        .entries
        .iter()
        .any(|e| alien_race(e, owner_race).is_some())
    {
        return 0;
    }
    let parse = |t: Option<Vec<u8>>| t.and_then(|b| cotoroid_formats::twoda::TwoDa::parse(&b).ok());
    let tables = parse(read_2da("alienvo")).zip(parse(read_2da("emotion")));
    let mut missing = 0;
    for e in &mut dlg.entries {
        if alien_race(e, owner_race).is_none() {
            continue;
        }
        let Some((alienvo, emotion)) = &tables else {
            missing += 1;
            continue;
        };
        if let Some(name) = alien_voice(e, owner_race, alienvo, emotion) {
            e.vo_resref = Some(cotoroid_formats::gff::ResRef::new(&name));
            e.sound = None;
        }
    }
    missing
}

/// Parses one conversation and reads its voice-over lengths. `read_2da` reads
/// a 2DA by name (only the alien voice tables, only for a conversation that
/// uses them).
#[must_use]
pub fn load_dialogue(
    name: &str,
    bytes: &[u8],
    wav_ms: &mut dyn FnMut(&str) -> Option<u64>,
    read_2da: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Option<LoadedDialogue> {
    let mut dlg = Dlg::parse(bytes).ok()?;
    let alien_voice_tables_missing = apply_alien_voices(&mut dlg, read_2da);
    let audio = dlg
        .entries
        .iter()
        .map(|e| {
            // One name serves the voice and the LIP: a populated
            // `Sound` without a WAV is no voice, whatever `VO_ResRef` holds.
            let field = if resref(e.sound.as_ref()).is_some() {
                VoiceField::Sound
            } else {
                VoiceField::VoResRef
            };
            let name = voice_name(e)?;
            let ms = wav_ms(&name)?;
            Some(EntryAudio {
                resref: name,
                ms,
                field,
            })
        })
        .collect();
    Some(LoadedDialogue {
        name: name.to_owned(),
        digest: sha256_hex(bytes),
        dlg,
        audio,
        alien_voice_tables_missing,
        camera_animations: None,
        stunt_animations: BTreeMap::new(),
        stunt_digests: BTreeMap::new(),
        stunt_area_space: BTreeMap::new(),
    })
}

/// Records in a conversation's `stunt_area_space` whether stunt model
/// `model` (lowercase) has its clips in area space (ADR-0033 amendment 2), from its own MDL as `read_mdl` gives it; a
/// model that does not resolve is left out (and so stages nothing). Every
/// path that loads a conversation's stunt models calls this: the module load
/// and the two restore paths.
pub(crate) fn note_stunt_area_space(
    area_space: &mut BTreeMap<String, BTreeSet<String>>,
    model: &str,
    read_mdl: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) {
    if let std::collections::btree_map::Entry::Vacant(e) = area_space.entry(model.to_owned())
        && let Some(bytes) = read_mdl(model)
    {
        e.insert(
            cotoroid_formats::mdl::stunt_area_clips(&bytes)
                .into_iter()
                .collect(),
        );
    }
}

/// A string constant that could be a resref: 1 to 16 characters, all
/// alphanumeric or `_` (lowercased).
fn resref_candidate(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() || bytes.len() > 16 {
        return None;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || *b == b'_')
        .then(|| String::from_utf8_lossy(bytes).to_ascii_lowercase())
}

/// The string constants of a program that could be resrefs, sorted.
pub(crate) fn constants(program: &Program) -> BTreeSet<String> {
    program
        .instructions()
        .iter()
        .filter_map(|i| match &i.operands {
            Operands::Str(s) => resref_candidate(s),
            _ => None,
        })
        .collect()
}

/// Access to the module's content while the library is built.
pub(crate) trait DialogueContent {
    /// The bytes of a DLG, if the stack holds one.
    fn read_dlg(&mut self, name: &str) -> Option<Vec<u8>>;
    /// The conversation as read before, when the content remembers it; the
    /// default remembers none.
    fn known_dialogue(&mut self, _name: &str) -> Option<Arc<LoadedDialogue>> {
        None
    }
    /// Whether the stack holds a DLG of this name (no read is recorded).
    fn dlg_exists(&mut self, name: &str) -> bool;
    /// The bytes of a script.
    fn read_ncs(&mut self, name: &str) -> Option<Vec<u8>>;
    /// The length of a voice in milliseconds, from its header.
    fn wav_ms(&mut self, name: &str) -> Option<u64>;
    /// The bytes of a 2DA; the default has none.
    fn read_2da(&mut self, _name: &str) -> Option<Vec<u8>> {
        None
    }
    /// The animations of a model (lowercase resref), supermodels included.
    /// The default has none: a content source without models times no
    /// camera animation.
    fn model_animations(&mut self, _name: &str) -> Option<Arc<ModelAnimations>> {
        None
    }
    /// (v15, ADR-0033) Reads raw bytes of an MDL file for stunt chain digest computation.
    fn read_mdl(&mut self, _name: &str) -> Option<Vec<u8>> {
        None
    }
}

/// The length of a WAV or MP3 from its bytes.
#[must_use]
pub fn wav_duration_ms(bytes: &[u8]) -> Option<u64> {
    WavInfo::parse(bytes).ok()?.duration_ms()
}

/// The length of the voice `read` finds, as the file the frontends play: the
/// first type of [`ResourceType::AUDIO`] there is.
pub(crate) fn voice_ms(read: &mut dyn FnMut(ResourceType) -> Option<Vec<u8>>) -> Option<u64> {
    let bytes = ResourceType::AUDIO.into_iter().find_map(read)?;
    wav_duration_ms(&bytes)
}

/// Reads a conversation from its bytes, with its voice-over lengths, camera
/// animations and stunt sources. `None` when it does not parse.
fn read_whole(
    name: &str,
    bytes: &[u8],
    content: &mut dyn DialogueContent,
) -> Option<LoadedDialogue> {
    let shared = std::cell::RefCell::new(&mut *content);
    let mut loaded = load_dialogue(
        name,
        bytes,
        &mut |w| shared.borrow_mut().wav_ms(w),
        &mut |t| shared.borrow_mut().read_2da(t),
    )?;
    loaded.camera_animations = loaded
        .camera_model()
        .and_then(|m| content.model_animations(&m));
    for stunt in &loaded.dlg.stunts {
        if let Some(r) = stunt.stunt_model.as_ref() {
            let model = r.as_str().trim().to_ascii_lowercase();
            if !model.is_empty() {
                if let std::collections::btree_map::Entry::Vacant(e) =
                    loaded.stunt_animations.entry(model.clone())
                    && let Some(anims) = content.model_animations(e.key())
                {
                    e.insert(anims);
                }
                note_stunt_area_space(&mut loaded.stunt_area_space, &model, &mut |m| {
                    content.read_mdl(m)
                });
                if let std::collections::btree_map::Entry::Vacant(e) =
                    loaded.stunt_digests.entry(model)
                    && let Some(digest) =
                        crate::script::animation::stunt_chain_digest(e.key(), &mut |m| {
                            content.read_mdl(m)
                        })
                {
                    e.insert(digest);
                }
            }
        }
    }
    Some(loaded)
}

/// Builds the library: the closure described in the module docs. Programs
/// the conversations name are added to `programs`.
pub(crate) fn build(
    named_by_objects: &BTreeSet<String>,
    programs: &mut BTreeMap<String, Arc<Program>>,
    cameras: BTreeMap<i32, EntityId>,
    content: &mut dyn DialogueContent,
) -> (DialogueLibrary, DialogueLoadReport) {
    let mut report = DialogueLoadReport {
        named_by_objects: named_by_objects.iter().cloned().collect(),
        cameras: cameras.len(),
        ..DialogueLoadReport::default()
    };
    let mut library = DialogueLibrary {
        dialogues: BTreeMap::new(),
        cameras,
    };
    let mut todo: BTreeSet<String> = named_by_objects.clone();
    let mut seen: BTreeSet<String> = named_by_objects.clone();
    let mut scanned: BTreeSet<String> = BTreeSet::new();
    let mut scripts_named: BTreeSet<String> = BTreeSet::new();
    let mut missing_scripts: BTreeSet<String> = BTreeSet::new();
    let mut unreadable_scripts: BTreeSet<String> = BTreeSet::new();
    let mut by_scripts: BTreeSet<String> = BTreeSet::new();
    loop {
        // Scan programs not yet scanned for conversation names.
        let fresh: Vec<String> = programs
            .keys()
            .filter(|k| !scanned.contains(*k))
            .cloned()
            .collect();
        for name in fresh {
            scanned.insert(name.clone());
            let Some(program) = programs.get(&name).cloned() else {
                continue;
            };
            for c in constants(&program) {
                if !seen.contains(&c) && content.dlg_exists(&c) {
                    seen.insert(c.clone());
                    by_scripts.insert(c.clone());
                    todo.insert(c);
                }
            }
        }
        let Some(name) = todo.pop_first() else {
            break;
        };
        if library.dialogues.len() >= MAX_DIALOGUES {
            report.truncated = true;
            break;
        }
        let Some(bytes) = content.read_dlg(&name) else {
            report.missing.push(name);
            continue;
        };
        let known = content.known_dialogue(&name);
        let Some(loaded) = known.or_else(|| read_whole(&name, &bytes, content).map(Arc::new))
        else {
            report.unreadable.push(name);
            continue;
        };
        for script in loaded.scripts() {
            scripts_named.insert(script.clone());
            if programs.contains_key(&script)
                || missing_scripts.contains(&script)
                || unreadable_scripts.contains(&script)
            {
                continue;
            }
            match content.read_ncs(&script) {
                None => {
                    missing_scripts.insert(script);
                }
                Some(b) => match Program::from_bytes(&script, &b) {
                    Ok(p) => {
                        programs.insert(script, Arc::new(p));
                    }
                    Err(_) => {
                        unreadable_scripts.insert(script);
                    }
                },
            }
        }
        report.entries += loaded.dlg.entries.len();
        report.alien_voice_tables_missing += loaded.alien_voice_tables_missing;
        for (i, a) in loaded.audio.iter().enumerate() {
            let named = loaded.entry(i).is_some_and(|e| voice_name(e).is_some());
            match (a, named) {
                (Some(_), _) => report.entries_voiced += 1,
                (None, true) => report.entries_voice_missing += 1,
                (None, false) => {}
            }
        }
        library.dialogues.insert(name, loaded);
    }
    report.loaded = library.dialogues.len();
    report.named_by_scripts = by_scripts.into_iter().collect();
    report.scripts_named = scripts_named.len();
    report.scripts_loaded = scripts_named
        .iter()
        .filter(|s| programs.contains_key(*s))
        .count();
    report.scripts_missing = missing_scripts.into_iter().collect();
    report.scripts_unreadable = unreadable_scripts.into_iter().collect();
    (library, report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resref_candidates_are_short_plain_names() {
        assert_eq!(resref_candidate(b"Abc_1"), Some("abc_1".into()));
        assert_eq!(resref_candidate(b""), None);
        assert_eq!(resref_candidate(b"a b"), None);
        assert_eq!(resref_candidate(&[b'a'; 17]), None);
        assert_eq!(resref_candidate(&[b'a'; 16]), Some("a".repeat(16)));
    }
}
