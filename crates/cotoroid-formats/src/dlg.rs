// SPDX-License-Identifier: GPL-3.0-or-later

//! DLG: a typed view over a parsed [`Gff`] holding a conversation.
//!
//! A conversation is a graph. NPC lines are the **entries**, player lines the
//! **replies**, and a **starting list** names the entries a conversation may
//! open with. Every node carries a list of links to the other kind of node:
//! an entry's `RepliesList` indexes the reply list, a reply's `EntriesList`
//! indexes the entry list. The byte layer is plain GFF (see
//! `specs/formats/gff.md`); the field inventory, the points where the
//! reference engines differ and the survey of the real files are in
//! `specs/formats/dlg.md`.
//!
//! # What the view guarantees
//!
//! * [`Dlg::from_gff`] / [`Dlg::parse`] never panic. A structurally wrong
//!   file (not a `DLG ` GFF, or a node list that is not a list) is a
//!   [`DlgError`]; everything else is read as far as it makes sense.
//! * Every field of every struct is either in a typed slot or in the struct's
//!   [`Extra`]; nothing is dropped. A known field with the wrong type, or a
//!   repeated one, is kept in `Extra` and described by a
//!   [`FieldAnomaly`](crate::gffview::FieldAnomaly).
//! * Links are **not trusted**. They are plain numbers until [`Dlg::validate`]
//!   checks them against the list they point into; a bad index never reaches
//!   a slice.
//! * [`Dlg::to_gff`] writes the view back in a fixed field order. It is a
//!   convenience for building synthetic files, not a byte-preserving writer:
//!   the original field order is not kept.
//!
//! Strings are the GFF layer's Windows-1252 text; resrefs are lowercase.

use std::collections::BTreeSet;
use std::fmt;

use crate::gff::{Field, FileType, Gff, GffError, LocString, ResRef, Struct, Value};
use crate::gffview::{
    Extra, as_f32, as_i32, as_list, as_loc, as_resref, as_string, as_u8, as_u16, as_u32, as_vec3,
    push_opt,
};

/// KotOR II fields that only the toolset's editor and the voice-over
/// recording pipeline use (change flags, node ids, recording marks). They
/// stay in the struct's [`Extra`] (their GFF type varies between files, so
/// a typed slot could not write them back as they were) and are not counted
/// as unmodelled.
pub const EDITOR_LABELS: &[&str] = &[
    "Changed",
    "NodeID",
    "VOTextChanged",
    "RecordNoOverri",
    "RecordNoVOOverri",
    "RecordVO",
    "DeletedVOFiles",
    "EditorInfo",
    "NextNodeID",
    "RecordNoVO",
];

/// The GFF file-type tag of a conversation.
pub const FILE_TYPE_TAG: &str = "DLG ";

/// Errors from reading a conversation.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum DlgError {
    /// The bytes are not a valid GFF.
    #[error("DLG: {0}")]
    Gff(#[from] GffError),
    /// The GFF has another file-type tag.
    #[error("DLG: file type is {0:?}, not \"DLG \"")]
    WrongFileType(String),
    /// A field that must be a list of structs has another type.
    #[error("DLG: `{0}` is present but is not a list")]
    NotAList(&'static str),
}

/// Which part of a conversation a finding is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum DlgPlace {
    /// The root struct.
    Header,
    /// An entry (NPC line).
    Entry,
    /// A reply (player line).
    Reply,
    /// A starting-list link.
    Start,
    /// A stunt-list item.
    Stunt,
}

/// A position inside a conversation: names and indices only, never content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DlgSite {
    /// The part.
    pub place: DlgPlace,
    /// Index into that part's list (0 for the header).
    pub index: usize,
    /// For a link of an entry or reply: its index in the node's link list.
    pub link: Option<usize>,
}

impl DlgSite {
    /// The header.
    #[must_use]
    pub const fn header() -> Self {
        Self {
            place: DlgPlace::Header,
            index: 0,
            link: None,
        }
    }

    /// A node.
    #[must_use]
    pub const fn node(place: DlgPlace, index: usize) -> Self {
        Self {
            place,
            index,
            link: None,
        }
    }

    /// A link of a node.
    #[must_use]
    pub const fn link(place: DlgPlace, index: usize, link: usize) -> Self {
        Self {
            place,
            index,
            link: Some(link),
        }
    }
}

impl fmt::Display for DlgSite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self.place {
            DlgPlace::Header => return f.write_str("header"),
            DlgPlace::Entry => "entry",
            DlgPlace::Reply => "reply",
            DlgPlace::Start => "start",
            DlgPlace::Stunt => "stunt",
        };
        match self.link {
            Some(l) => write!(f, "{name} {} link {l}", self.index),
            None => write!(f, "{name} {}", self.index),
        }
    }
}

/// The conversation-wide fields (the root struct).
///
/// Every field is `Option` because the files do not always carry them; the
/// survey of the real files is in the spec.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DlgHeader {
    /// `DelayEntry`: seconds to wait before each entry.
    pub delay_entry: Option<u32>,
    /// `DelayReply`: seconds to wait before each reply.
    pub delay_reply: Option<u32>,
    /// `NumWords`: word count of the whole conversation (an editor statistic).
    pub num_words: Option<u32>,
    /// `EndConversation`: script run when the conversation ends normally.
    pub end_conversation: Option<ResRef>,
    /// `EndConverAbort`: script run when it is aborted.
    pub end_conver_abort: Option<ResRef>,
    /// `Skippable`: whether lines may be skipped.
    pub skippable: Option<u8>,
    /// `CameraModel`: the cutscene camera model.
    pub camera_model: Option<ResRef>,
    /// `ConversationType`: human, computer or other conversation style.
    pub conversation_type: Option<i32>,
    /// `ComputerType`: computer-terminal presentation.
    pub computer_type: Option<u8>,
    /// `AmbientTrack`: music played during the conversation.
    pub ambient_track: Option<ResRef>,
    /// `AnimatedCut`: whether the conversation is an animated cutscene.
    pub animated_cut: Option<u8>,
    /// `OldHitCheck`: legacy hit-check flag.
    pub old_hit_check: Option<u8>,
    /// `UnequipHItem`: hide the participants' head gear (mask, helmet) while
    /// the conversation lasts. Read as the head-gear option (KotOR.js
    /// `unequipHeadItem`; ADR-0018 amendment 4). The "H" is read as "head",
    /// not "hand".
    pub unequip_h_item: Option<u8>,
    /// `UnequipItems`: hide the participants' held items (weapons in the
    /// hands) while the conversation lasts (KotOR.js clears the two hand
    /// slots; ADR-0018 amendment 4).
    pub unequip_items: Option<u8>,
    /// `VO_ID`: the prefix of the conversation's voice-over resrefs.
    pub vo_id: Option<String>,
    /// `AlienRaceOwner` (KotOR II): presentation flag, alien-race speech
    /// treatment of the owner. Held, not yet used.
    pub alien_race_owner: Option<i32>,
    /// `PostProcOwner` (KotOR II): post-process of the owner. Held, not yet
    /// used.
    pub post_proc_owner: Option<i32>,
}

impl DlgHeader {
    /// Whether the conversation is choreographed in area space, so that its
    /// `StuntList` participants are staged (ADR-0033 amendment 1): it is
    /// marked an animated cutscene (`AnimatedCut` non-zero), or it names a
    /// `CameraModel`, whose clips are in the area's frame like the stunt
    /// clips that go with them. A conversation with neither is not staged.
    #[must_use]
    pub fn stages_stunt_actors(&self) -> bool {
        self.animated_cut.is_some_and(|a| a != 0)
            || self
                .camera_model
                .as_ref()
                .is_some_and(|m| !m.as_str().trim().is_empty())
    }
}

impl Dlg {
    /// The stunt models the `StuntList` names (lowercase, blanks left out), in
    /// list order.
    pub fn stunt_models(&self) -> impl Iterator<Item = String> + '_ {
        self.stunts.iter().filter_map(|s| {
            s.stunt_model
                .as_ref()
                .map(|r| r.as_str().trim().to_ascii_lowercase())
                .filter(|m| !m.is_empty())
        })
    }

    /// Whether the conversation stages its `StuntList` participants: the
    /// header says so ([`DlgHeader::stages_stunt_actors`]), or it names stunt
    /// models and `area_space` holds for every one of them (ADR-0033
    /// amendment 2): its clips key the `cutscenedummy` in area space
    /// (`mdl::stunt_clips_in_area_space`). K1CP gives a conversation with
    /// neither flag nor camera model an area-space death clip this way.
    pub fn stages_stunt_actors_with(&self, mut area_space: impl FnMut(&str) -> bool) -> bool {
        if self.header.stages_stunt_actors() {
            return true;
        }
        let mut any = false;
        for model in self.stunt_models() {
            if !area_space(&model) {
                return false;
            }
            any = true;
        }
        any
    }
}

/// One animation to play on a participant while a line is spoken.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DlgAnim {
    /// The GFF struct id.
    pub struct_id: u32,
    /// `Participant`: the tag of the animated object.
    pub participant: Option<String>,
    /// `Animation`: the animation id.
    pub animation: Option<u16>,
    /// Fields not taken above.
    pub extra: Extra,
}

/// The labels of one script's parameter set (see [`ScriptParams`]).
#[derive(Debug, Clone, Copy)]
struct ParamLabels {
    ints: [&'static str; 5],
    text: &'static str,
}

/// A link's parameters of `Active`.
const LINK_A: ParamLabels = ParamLabels {
    ints: ["Param1", "Param2", "Param3", "Param4", "Param5"],
    text: "ParamStrA",
};
/// A link's parameters of `Active2`.
const LINK_B: ParamLabels = ParamLabels {
    ints: ["Param1b", "Param2b", "Param3b", "Param4b", "Param5b"],
    text: "ParamStrB",
};
/// A node's parameters of `Script`.
const NODE_A: ParamLabels = ParamLabels {
    ints: [
        "ActionParam1",
        "ActionParam2",
        "ActionParam3",
        "ActionParam4",
        "ActionParam5",
    ],
    text: "ActionParamStrA",
};
/// A node's parameters of `Script2`.
const NODE_B: ParamLabels = ParamLabels {
    ints: [
        "ActionParam1b",
        "ActionParam2b",
        "ActionParam3b",
        "ActionParam4b",
        "ActionParam5b",
    ],
    text: "ActionParamStrB",
};

/// The parameters a conversation hands to one of its scripts (KotOR II):
/// five integers and one string, read by the script through
/// `GetScriptParameter(1..=5)` and `GetScriptStringParameter()`. Absent
/// fields stay `None` (a KotOR I file has none); a script sees 0 and the
/// empty string for them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScriptParams {
    /// The five integers, in order (`Param1`..`5`, `ActionParam1`..`5`, with
    /// a `b` suffix for the second script).
    pub ints: [Option<i32>; 5],
    /// The string (`ParamStrA`/`ParamStrB`, `ActionParamStrA`/`B`).
    pub text: Option<String>,
}

impl ScriptParams {
    /// No parameter is present.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ints.iter().all(Option::is_none) && self.text.is_none()
    }

    /// The integer values a script reads, absent ones as 0.
    #[must_use]
    pub fn values(&self) -> [i32; 5] {
        self.ints.map(|v| v.unwrap_or(0))
    }

    /// The string a script reads, absent as empty.
    #[must_use]
    pub fn string(&self) -> &str {
        self.text.as_deref().unwrap_or("")
    }

    /// Take `f` if its label is one of `labels`; false if it is not.
    fn read(&mut self, extra: &mut Extra, f: &Field, labels: &ParamLabels) -> bool {
        if let Some(i) = labels.ints.iter().position(|l| *l == f.label) {
            extra.take(&mut self.ints[i], f, as_i32(&f.value));
            true
        } else if labels.text == f.label {
            extra.take(&mut self.text, f, as_string(&f.value));
            true
        } else {
            false
        }
    }

    fn write(&self, s: &mut Struct, labels: &ParamLabels) {
        for (label, v) in labels.ints.iter().zip(self.ints) {
            push_opt(s, label, v.map(Value::Int));
        }
        push_opt(s, labels.text, self.text.clone().map(Value::ExoString));
    }
}

/// A link from a node (or the starting list) to another node.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DlgLink {
    /// The GFF struct id.
    pub struct_id: u32,
    /// `Index`: the target's index in the entry list or the reply list.
    /// **Untrusted** until [`Dlg::validate`].
    pub index: Option<u32>,
    /// `Active`: the conditional script; the link is offered only if it
    /// returns true. Empty or absent means always.
    pub active: Option<ResRef>,
    /// `IsChild`: set on links that are child links of a "shared" node.
    pub is_child: Option<u8>,
    /// `LinkComment`: an editor comment.
    pub link_comment: Option<String>,
    /// `Not` (KotOR II): the result of `Active` is negated.
    pub not: Option<u8>,
    /// `Active2` (KotOR II): a second conditional script, combined with
    /// `Active` by `Logic`. Empty or absent means none.
    pub active2: Option<ResRef>,
    /// `Not2` (KotOR II): the result of `Active2` is negated.
    pub not2: Option<u8>,
    /// `Logic` (KotOR II): how `Active` and `Active2` combine when both are
    /// named; 0 is AND, any other value OR (provisional).
    pub logic: Option<i32>,
    /// `Param1`..`5`, `ParamStrA` (KotOR II): the parameters of `Active`.
    pub params: ScriptParams,
    /// `Param1b`..`5b`, `ParamStrB` (KotOR II): the parameters of `Active2`.
    pub params2: ScriptParams,
    /// Fields not taken above.
    pub extra: Extra,
}

/// An entry (NPC line) or a reply (player line).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DlgNode {
    /// The GFF struct id.
    pub struct_id: u32,
    /// `Speaker`: the tag of the speaking object (entries only; empty means
    /// the conversation owner).
    pub speaker: Option<String>,
    /// `Listener`: the tag of the object addressed.
    pub listener: Option<String>,
    /// `Text`: a talk-table reference, embedded substrings, or both.
    pub text: Option<LocString>,
    /// `VO_ResRef`: the voice-over WAV.
    pub vo_resref: Option<ResRef>,
    /// `Sound`: a sound effect played with the line.
    pub sound: Option<ResRef>,
    /// `SoundExists`: editor flag for `Sound`.
    pub sound_exists: Option<u8>,
    /// `Script`: the action script run when the line is spoken.
    pub script: Option<ResRef>,
    /// `Delay`: delay before the line, in milliseconds (`0xFFFFFFFF` means
    /// "use the voice-over length").
    pub delay: Option<u32>,
    /// `Comment`: an editor comment.
    pub comment: Option<String>,
    /// `Quest`: the tag of a journal category this line updates.
    pub quest: Option<String>,
    /// `QuestEntry`: the journal entry id to set.
    pub quest_entry: Option<u32>,
    /// `PlotIndex`: plot (XP) index; `-1` means none.
    pub plot_index: Option<i32>,
    /// `PlotXPPercentage`: share of the plot XP awarded.
    pub plot_xp_percentage: Option<f32>,
    /// `WaitFlags`: camera/animation wait flags.
    pub wait_flags: Option<u32>,
    /// `CameraAngle`: camera angle code.
    pub camera_angle: Option<u32>,
    /// `CameraID`: static camera id (`-1` none).
    pub camera_id: Option<i32>,
    /// `CameraAnimation`: camera animation id.
    pub camera_animation: Option<u16>,
    /// `CamFieldOfView`.
    pub cam_field_of_view: Option<f32>,
    /// `CamHeightOffset`.
    pub cam_height_offset: Option<f32>,
    /// `TarHeightOffset`.
    pub tar_height_offset: Option<f32>,
    /// `CamVidEffect`: video effect id (`-1` none).
    pub cam_vid_effect: Option<i32>,
    /// `FadeType`.
    pub fade_type: Option<u8>,
    /// `FadeColor`.
    pub fade_color: Option<[f32; 3]>,
    /// `FadeDelay`.
    pub fade_delay: Option<f32>,
    /// `FadeLength`.
    pub fade_length: Option<f32>,
    /// `AnimList`: animations to play during the line.
    pub anims: Vec<DlgAnim>,
    /// `RepliesList`: links to replies (the proper list of an entry).
    /// `None` if the field is absent.
    pub reply_links: Option<Vec<DlgLink>>,
    /// `EntriesList`: links to entries (the proper list of a reply).
    /// `None` if the field is absent.
    pub entry_links: Option<Vec<DlgLink>>,
    /// `ActionParam1`..`5`, `ActionParamStrA` (KotOR II): the parameters of
    /// `Script`.
    pub script_params: ScriptParams,
    /// `Script2` (KotOR II): a second action script, run after `Script`.
    pub script2: Option<ResRef>,
    /// `ActionParam1b`..`5b`, `ActionParamStrB` (KotOR II): the parameters
    /// of `Script2`.
    pub script2_params: ScriptParams,
    /// `NodeUnskippable` (KotOR II): the line cannot be skipped (non-zero;
    /// the core refuses a skip of such a line; provisional).
    pub node_unskippable: Option<i32>,
    /// `Emotion` (KotOR II): the speaker's facial emotion for the line. Held.
    pub emotion: Option<i32>,
    /// `FacialAnim` (KotOR II): the speaker's facial animation for the line.
    /// Held.
    pub facial_anim: Option<i32>,
    /// `AlienRaceNode` (KotOR II): the line is spoken in an alien-race voice
    /// treatment. Held.
    pub alien_race_node: Option<i32>,
    /// `PostProcNode` (KotOR II): a post-process effect for the line. Held.
    pub post_proc_node: Option<i32>,
    /// Fields not taken above: the KotOR II editor bookkeeping ([`EDITOR_LABELS`])
    /// and anything unknown.
    pub extra: Extra,
}

/// A stunt: a model that stands in for a participant during an animated cut.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DlgStunt {
    /// The GFF struct id.
    pub struct_id: u32,
    /// `Participant`: the tag of the replaced object.
    pub participant: Option<String>,
    /// `StuntModel`: the stunt model resref.
    pub stunt_model: Option<ResRef>,
    /// Fields not taken above.
    pub extra: Extra,
}

/// A parsed conversation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Dlg {
    /// The root struct's id.
    pub struct_id: u32,
    /// The conversation-wide fields.
    pub header: DlgHeader,
    /// `EntryList`: the NPC lines.
    pub entries: Vec<DlgNode>,
    /// `ReplyList`: the player lines.
    pub replies: Vec<DlgNode>,
    /// `StartingList`: the entries a conversation may open with, in order.
    pub starting: Vec<DlgLink>,
    /// `StuntList`.
    pub stunts: Vec<DlgStunt>,
    /// Root fields not taken above.
    pub extra: Extra,
}

// ---------------------------------------------------------------------------
// Reading
// ---------------------------------------------------------------------------

fn list_items<'a>(f: &'a Field, name: &'static str) -> Result<&'a [Struct], DlgError> {
    as_list(&f.value).ok_or(DlgError::NotAList(name))
}

fn parse_anim(s: &Struct) -> DlgAnim {
    let mut a = DlgAnim {
        struct_id: s.id,
        ..DlgAnim::default()
    };
    for f in &s.fields {
        match f.label.as_str() {
            "Participant" => a.extra.take(&mut a.participant, f, as_string(&f.value)),
            "Animation" => a.extra.take(&mut a.animation, f, as_u16(&f.value)),
            _ => a.extra.keep(f),
        }
    }
    a
}

fn parse_link(s: &Struct) -> DlgLink {
    let mut l = DlgLink {
        struct_id: s.id,
        ..DlgLink::default()
    };
    for f in &s.fields {
        match f.label.as_str() {
            "Index" => l.extra.take(&mut l.index, f, as_u32(&f.value)),
            "Active" => l.extra.take(&mut l.active, f, as_resref(&f.value)),
            "IsChild" => l.extra.take(&mut l.is_child, f, as_u8(&f.value)),
            "LinkComment" => l.extra.take(&mut l.link_comment, f, as_string(&f.value)),
            "Not" => l.extra.take(&mut l.not, f, as_u8(&f.value)),
            "Active2" => l.extra.take(&mut l.active2, f, as_resref(&f.value)),
            "Not2" => l.extra.take(&mut l.not2, f, as_u8(&f.value)),
            "Logic" => l.extra.take(&mut l.logic, f, as_i32(&f.value)),
            _ => {
                if !l.params.read(&mut l.extra, f, &LINK_A)
                    && !l.params2.read(&mut l.extra, f, &LINK_B)
                {
                    l.extra.keep(f);
                }
            }
        }
    }
    l
}

fn parse_stunt(s: &Struct) -> DlgStunt {
    let mut d = DlgStunt {
        struct_id: s.id,
        ..DlgStunt::default()
    };
    for f in &s.fields {
        match f.label.as_str() {
            "Participant" => d.extra.take(&mut d.participant, f, as_string(&f.value)),
            "StuntModel" => d.extra.take(&mut d.stunt_model, f, as_resref(&f.value)),
            _ => d.extra.keep(f),
        }
    }
    d
}

/// Read a list-of-structs field into a slot, converting each item.
fn take_items<T>(
    extra: &mut Extra,
    slot: &mut Option<Vec<T>>,
    f: &Field,
    convert: fn(&Struct) -> T,
) {
    let value = as_list(&f.value).map(|items| items.iter().map(convert).collect());
    extra.take(slot, f, value);
}

fn parse_node(s: &Struct) -> DlgNode {
    let mut n = DlgNode {
        struct_id: s.id,
        ..DlgNode::default()
    };
    let mut anims: Option<Vec<DlgAnim>> = None;
    for f in &s.fields {
        let v = &f.value;
        let x = &mut n.extra;
        match f.label.as_str() {
            "Speaker" => x.take(&mut n.speaker, f, as_string(v)),
            "Listener" => x.take(&mut n.listener, f, as_string(v)),
            "Text" => x.take(&mut n.text, f, as_loc(v)),
            "VO_ResRef" => x.take(&mut n.vo_resref, f, as_resref(v)),
            "Sound" => x.take(&mut n.sound, f, as_resref(v)),
            "SoundExists" => x.take(&mut n.sound_exists, f, as_u8(v)),
            "Script" => x.take(&mut n.script, f, as_resref(v)),
            "Delay" => x.take(&mut n.delay, f, as_u32(v)),
            "Comment" => x.take(&mut n.comment, f, as_string(v)),
            "Quest" => x.take(&mut n.quest, f, as_string(v)),
            "QuestEntry" => x.take(&mut n.quest_entry, f, as_u32(v)),
            "PlotIndex" => x.take(&mut n.plot_index, f, as_i32(v)),
            "PlotXPPercentage" => x.take(&mut n.plot_xp_percentage, f, as_f32(v)),
            "WaitFlags" => x.take(&mut n.wait_flags, f, as_u32(v)),
            "CameraAngle" => x.take(&mut n.camera_angle, f, as_u32(v)),
            "CameraID" => x.take(&mut n.camera_id, f, as_i32(v)),
            "CameraAnimation" => x.take(&mut n.camera_animation, f, as_u16(v)),
            "CamFieldOfView" => x.take(&mut n.cam_field_of_view, f, as_f32(v)),
            "CamHeightOffset" => x.take(&mut n.cam_height_offset, f, as_f32(v)),
            "TarHeightOffset" => x.take(&mut n.tar_height_offset, f, as_f32(v)),
            "CamVidEffect" => x.take(&mut n.cam_vid_effect, f, as_i32(v)),
            "FadeType" => x.take(&mut n.fade_type, f, as_u8(v)),
            "FadeColor" => x.take(&mut n.fade_color, f, as_vec3(v)),
            "FadeDelay" => x.take(&mut n.fade_delay, f, as_f32(v)),
            "FadeLength" => x.take(&mut n.fade_length, f, as_f32(v)),
            "AnimList" => take_items(x, &mut anims, f, parse_anim),
            "RepliesList" => take_items(x, &mut n.reply_links, f, parse_link),
            "EntriesList" => take_items(x, &mut n.entry_links, f, parse_link),
            "Script2" => x.take(&mut n.script2, f, as_resref(v)),
            "NodeUnskippable" => x.take(&mut n.node_unskippable, f, as_i32(v)),
            "Emotion" => x.take(&mut n.emotion, f, as_i32(v)),
            "FacialAnim" => x.take(&mut n.facial_anim, f, as_i32(v)),
            "AlienRaceNode" => x.take(&mut n.alien_race_node, f, as_i32(v)),
            "PostProcNode" => x.take(&mut n.post_proc_node, f, as_i32(v)),
            _ => {
                if !n.script_params.read(x, f, &NODE_A) && !n.script2_params.read(x, f, &NODE_B) {
                    x.keep(f);
                }
            }
        }
    }
    n.anims = anims.unwrap_or_default();
    n
}

impl Dlg {
    /// Read the view from a parsed GFF.
    ///
    /// # Errors
    ///
    /// [`DlgError::WrongFileType`] if the tag is not `DLG `;
    /// [`DlgError::NotAList`] if `EntryList`, `ReplyList`, `StartingList` or
    /// `StuntList` is present but is not a list.
    pub fn from_gff(gff: &Gff) -> Result<Self, DlgError> {
        if gff.file_type.to_text() != FILE_TYPE_TAG {
            return Err(DlgError::WrongFileType(gff.file_type.to_text()));
        }
        let mut d = Self {
            struct_id: gff.root.id,
            ..Self::default()
        };
        for f in &gff.root.fields {
            let v = &f.value;
            let h = &mut d.header;
            let x = &mut d.extra;
            match f.label.as_str() {
                "DelayEntry" => x.take(&mut h.delay_entry, f, as_u32(v)),
                "DelayReply" => x.take(&mut h.delay_reply, f, as_u32(v)),
                "NumWords" => x.take(&mut h.num_words, f, as_u32(v)),
                "EndConversation" => x.take(&mut h.end_conversation, f, as_resref(v)),
                "EndConverAbort" => x.take(&mut h.end_conver_abort, f, as_resref(v)),
                "Skippable" => x.take(&mut h.skippable, f, as_u8(v)),
                "CameraModel" => x.take(&mut h.camera_model, f, as_resref(v)),
                "ConversationType" => x.take(&mut h.conversation_type, f, as_i32(v)),
                "ComputerType" => x.take(&mut h.computer_type, f, as_u8(v)),
                "AmbientTrack" => x.take(&mut h.ambient_track, f, as_resref(v)),
                "AnimatedCut" => x.take(&mut h.animated_cut, f, as_u8(v)),
                "OldHitCheck" => x.take(&mut h.old_hit_check, f, as_u8(v)),
                "UnequipHItem" => x.take(&mut h.unequip_h_item, f, as_u8(v)),
                "UnequipItems" => x.take(&mut h.unequip_items, f, as_u8(v)),
                "VO_ID" => x.take(&mut h.vo_id, f, as_string(v)),
                "AlienRaceOwner" => x.take(&mut h.alien_race_owner, f, as_i32(v)),
                "PostProcOwner" => x.take(&mut h.post_proc_owner, f, as_i32(v)),
                "EntryList" => {
                    let items = list_items(f, "EntryList")?;
                    if d.entries.is_empty() {
                        d.entries = items.iter().map(parse_node).collect();
                    } else {
                        x.reject(f, crate::gffview::AnomalyKind::Duplicate);
                    }
                }
                "ReplyList" => {
                    let items = list_items(f, "ReplyList")?;
                    if d.replies.is_empty() {
                        d.replies = items.iter().map(parse_node).collect();
                    } else {
                        x.reject(f, crate::gffview::AnomalyKind::Duplicate);
                    }
                }
                "StartingList" => {
                    let items = list_items(f, "StartingList")?;
                    if d.starting.is_empty() {
                        d.starting = items.iter().map(parse_link).collect();
                    } else {
                        x.reject(f, crate::gffview::AnomalyKind::Duplicate);
                    }
                }
                "StuntList" => {
                    let items = list_items(f, "StuntList")?;
                    if d.stunts.is_empty() {
                        d.stunts = items.iter().map(parse_stunt).collect();
                    } else {
                        x.reject(f, crate::gffview::AnomalyKind::Duplicate);
                    }
                }
                _ => x.keep(f),
            }
        }
        Ok(d)
    }

    /// Parse a binary DLG.
    ///
    /// # Errors
    ///
    /// A [`DlgError`]; never panics.
    pub fn parse(data: &[u8]) -> Result<Self, DlgError> {
        Self::from_gff(&Gff::parse(data)?)
    }

    /// The nodes of one kind.
    #[must_use]
    pub fn nodes(&self, place: DlgPlace) -> &[DlgNode] {
        match place {
            DlgPlace::Entry => &self.entries,
            DlgPlace::Reply => &self.replies,
            _ => &[],
        }
    }
}

// ---------------------------------------------------------------------------
// Writing (synthetic files)
// ---------------------------------------------------------------------------

fn link_to_struct(l: &DlgLink) -> Struct {
    let mut s = Struct::new(l.struct_id);
    push_opt(&mut s, "Index", l.index.map(Value::Dword));
    push_opt(&mut s, "Active", l.active.clone().map(Value::ResRef));
    push_opt(&mut s, "IsChild", l.is_child.map(Value::Byte));
    push_opt(
        &mut s,
        "LinkComment",
        l.link_comment.clone().map(Value::ExoString),
    );
    push_opt(&mut s, "Not", l.not.map(Value::Byte));
    push_opt(&mut s, "Active2", l.active2.clone().map(Value::ResRef));
    push_opt(&mut s, "Not2", l.not2.map(Value::Byte));
    push_opt(&mut s, "Logic", l.logic.map(Value::Int));
    l.params.write(&mut s, &LINK_A);
    l.params2.write(&mut s, &LINK_B);
    s.fields.extend(l.extra.fields.iter().cloned());
    s
}

fn links_value(links: &[DlgLink]) -> Value {
    Value::List(links.iter().map(link_to_struct).collect())
}

fn node_to_struct(n: &DlgNode) -> Struct {
    let mut s = Struct::new(n.struct_id);
    push_opt(&mut s, "Speaker", n.speaker.clone().map(Value::ExoString));
    push_opt(&mut s, "Listener", n.listener.clone().map(Value::ExoString));
    push_opt(&mut s, "Text", n.text.clone().map(Value::LocString));
    push_opt(&mut s, "VO_ResRef", n.vo_resref.clone().map(Value::ResRef));
    push_opt(&mut s, "Sound", n.sound.clone().map(Value::ResRef));
    push_opt(&mut s, "SoundExists", n.sound_exists.map(Value::Byte));
    push_opt(&mut s, "Script", n.script.clone().map(Value::ResRef));
    push_opt(&mut s, "Delay", n.delay.map(Value::Dword));
    push_opt(&mut s, "Comment", n.comment.clone().map(Value::ExoString));
    push_opt(&mut s, "Quest", n.quest.clone().map(Value::ExoString));
    push_opt(&mut s, "QuestEntry", n.quest_entry.map(Value::Dword));
    push_opt(&mut s, "PlotIndex", n.plot_index.map(Value::Int));
    push_opt(
        &mut s,
        "PlotXPPercentage",
        n.plot_xp_percentage.map(Value::Float),
    );
    push_opt(&mut s, "WaitFlags", n.wait_flags.map(Value::Dword));
    push_opt(&mut s, "CameraAngle", n.camera_angle.map(Value::Dword));
    push_opt(&mut s, "CameraID", n.camera_id.map(Value::Int));
    push_opt(
        &mut s,
        "CameraAnimation",
        n.camera_animation.map(Value::Word),
    );
    push_opt(
        &mut s,
        "CamFieldOfView",
        n.cam_field_of_view.map(Value::Float),
    );
    push_opt(
        &mut s,
        "CamHeightOffset",
        n.cam_height_offset.map(Value::Float),
    );
    push_opt(
        &mut s,
        "TarHeightOffset",
        n.tar_height_offset.map(Value::Float),
    );
    push_opt(&mut s, "CamVidEffect", n.cam_vid_effect.map(Value::Int));
    push_opt(&mut s, "FadeType", n.fade_type.map(Value::Byte));
    push_opt(&mut s, "FadeColor", n.fade_color.map(Value::Vector));
    push_opt(&mut s, "FadeDelay", n.fade_delay.map(Value::Float));
    push_opt(&mut s, "FadeLength", n.fade_length.map(Value::Float));
    s.push(
        "AnimList",
        Value::List(
            n.anims
                .iter()
                .map(|a| {
                    let mut t = Struct::new(a.struct_id);
                    push_opt(
                        &mut t,
                        "Participant",
                        a.participant.clone().map(Value::ExoString),
                    );
                    push_opt(&mut t, "Animation", a.animation.map(Value::Word));
                    t.fields.extend(a.extra.fields.iter().cloned());
                    t
                })
                .collect(),
        ),
    );
    if let Some(l) = &n.reply_links {
        s.push("RepliesList", links_value(l));
    }
    if let Some(l) = &n.entry_links {
        s.push("EntriesList", links_value(l));
    }
    push_opt(&mut s, "Script2", n.script2.clone().map(Value::ResRef));
    n.script_params.write(&mut s, &NODE_A);
    n.script2_params.write(&mut s, &NODE_B);
    push_opt(
        &mut s,
        "NodeUnskippable",
        n.node_unskippable.map(Value::Int),
    );
    push_opt(&mut s, "Emotion", n.emotion.map(Value::Int));
    push_opt(&mut s, "FacialAnim", n.facial_anim.map(Value::Int));
    push_opt(&mut s, "AlienRaceNode", n.alien_race_node.map(Value::Int));
    push_opt(&mut s, "PostProcNode", n.post_proc_node.map(Value::Int));
    s.fields.extend(n.extra.fields.iter().cloned());
    s
}

impl Dlg {
    /// Write the view as a GFF in a fixed field order. Fields held in
    /// [`Extra`] are appended after the typed ones, so a file read and
    /// written again keeps all its data but not necessarily its field order.
    #[must_use]
    pub fn to_gff(&self) -> Gff {
        let mut root = Struct::new(self.struct_id);
        let h = &self.header;
        push_opt(&mut root, "DelayEntry", h.delay_entry.map(Value::Dword));
        push_opt(&mut root, "DelayReply", h.delay_reply.map(Value::Dword));
        push_opt(&mut root, "NumWords", h.num_words.map(Value::Dword));
        push_opt(
            &mut root,
            "EndConversation",
            h.end_conversation.clone().map(Value::ResRef),
        );
        push_opt(
            &mut root,
            "EndConverAbort",
            h.end_conver_abort.clone().map(Value::ResRef),
        );
        push_opt(&mut root, "Skippable", h.skippable.map(Value::Byte));
        push_opt(
            &mut root,
            "CameraModel",
            h.camera_model.clone().map(Value::ResRef),
        );
        push_opt(
            &mut root,
            "ConversationType",
            h.conversation_type.map(Value::Int),
        );
        push_opt(&mut root, "ComputerType", h.computer_type.map(Value::Byte));
        push_opt(
            &mut root,
            "AmbientTrack",
            h.ambient_track.clone().map(Value::ResRef),
        );
        push_opt(&mut root, "AnimatedCut", h.animated_cut.map(Value::Byte));
        push_opt(&mut root, "OldHitCheck", h.old_hit_check.map(Value::Byte));
        push_opt(&mut root, "UnequipHItem", h.unequip_h_item.map(Value::Byte));
        push_opt(&mut root, "UnequipItems", h.unequip_items.map(Value::Byte));
        push_opt(&mut root, "VO_ID", h.vo_id.clone().map(Value::ExoString));
        push_opt(
            &mut root,
            "AlienRaceOwner",
            h.alien_race_owner.map(Value::Int),
        );
        push_opt(
            &mut root,
            "PostProcOwner",
            h.post_proc_owner.map(Value::Int),
        );
        root.push(
            "EntryList",
            Value::List(self.entries.iter().map(node_to_struct).collect()),
        );
        root.push(
            "ReplyList",
            Value::List(self.replies.iter().map(node_to_struct).collect()),
        );
        root.push("StartingList", links_value(&self.starting));
        root.push(
            "StuntList",
            Value::List(
                self.stunts
                    .iter()
                    .map(|d| {
                        let mut t = Struct::new(d.struct_id);
                        push_opt(
                            &mut t,
                            "Participant",
                            d.participant.clone().map(Value::ExoString),
                        );
                        push_opt(
                            &mut t,
                            "StuntModel",
                            d.stunt_model.clone().map(Value::ResRef),
                        );
                        t.fields.extend(d.extra.fields.iter().cloned());
                        t
                    })
                    .collect(),
            ),
        );
        root.fields.extend(self.extra.fields.iter().cloned());
        Gff {
            file_type: FileType::from_tag(FILE_TYPE_TAG).unwrap_or(FileType(*b"DLG ")),
            root,
        }
    }

    /// Serialise as a binary DLG.
    ///
    /// # Errors
    ///
    /// The GFF writer's error (for example a label that is too long).
    pub fn to_bytes(&self) -> Result<Vec<u8>, GffError> {
        self.to_gff().to_bytes()
    }
}

// ---------------------------------------------------------------------------
// Validation and graph analysis
// ---------------------------------------------------------------------------

/// What is wrong with a link or a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum DlgIssueKind {
    /// A link has no `Index`, or an `Index` that is not a valid number.
    LinkWithoutIndex,
    /// A link's index is not smaller than the list it points into.
    LinkOutOfRange {
        /// The index.
        index: u32,
        /// The length of the target list.
        len: usize,
    },
    /// An entry has an `EntriesList`, or a reply has a `RepliesList`: a list
    /// of links to the wrong kind of node. Counted once per node; the links
    /// in it are not followed.
    WrongLinkList,
}

/// A problem found by [`Dlg::validate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DlgIssue {
    /// Where.
    pub site: DlgSite,
    /// What.
    pub kind: DlgIssueKind,
}

/// The result of [`Dlg::validate`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DlgValidation {
    /// Every problem, in a stable order: header, starting list, entries,
    /// replies; links in list order.
    pub issues: Vec<DlgIssue>,
    /// Links examined (starting list included).
    pub links_checked: usize,
    /// Of those, links whose index points into the right list.
    pub links_in_range: usize,
    /// Entries and replies examined for the wrong-link-list problem.
    pub nodes_checked: usize,
    /// Entries reachable from the starting list.
    pub reachable_entries: usize,
    /// Replies reachable from the starting list.
    pub reachable_replies: usize,
    /// Entry indices not reachable from the starting list, ascending.
    pub unreachable_entries: Vec<usize>,
    /// Reply indices not reachable from the starting list, ascending.
    pub unreachable_replies: Vec<usize>,
    /// Edges that close a cycle in a depth-first walk from the starting list.
    /// A conversation may legitimately loop back to an earlier line; this is
    /// a count, not an error.
    pub back_edges: usize,
}

impl DlgValidation {
    /// Issues of the wrong-link-list kind.
    #[must_use]
    pub fn wrong_link_lists(&self) -> usize {
        self.issues
            .iter()
            .filter(|i| matches!(i.kind, DlgIssueKind::WrongLinkList))
            .count()
    }

    /// Issues of the out-of-range kind.
    #[must_use]
    pub fn out_of_range(&self) -> usize {
        self.issues
            .iter()
            .filter(|i| matches!(i.kind, DlgIssueKind::LinkOutOfRange { .. }))
            .count()
    }
}

/// Resolve a link's index against a list length.
fn link_target(link: &DlgLink, len: usize) -> Result<usize, DlgIssueKind> {
    let Some(raw) = link.index else {
        return Err(DlgIssueKind::LinkWithoutIndex);
    };
    match usize::try_from(raw) {
        Ok(i) if i < len => Ok(i),
        _ => Err(DlgIssueKind::LinkOutOfRange { index: raw, len }),
    }
}

impl Dlg {
    /// The links of a node that lead onward: an entry's `RepliesList` or a
    /// reply's `EntriesList`. A node of the other kind's list is not
    /// included (see [`DlgIssueKind::WrongLinkList`]).
    #[must_use]
    pub fn onward_links(&self, place: DlgPlace, index: usize) -> &[DlgLink] {
        let node = self.nodes(place).get(index);
        let list = match (place, node) {
            (DlgPlace::Entry, Some(n)) => n.reply_links.as_deref(),
            (DlgPlace::Reply, Some(n)) => n.entry_links.as_deref(),
            _ => None,
        };
        list.unwrap_or(&[])
    }

    /// Check every link and walk the graph.
    ///
    /// Nothing here trusts the file: an index that is out of range is an
    /// issue and is not followed, and the walk is iterative so a long chain
    /// or a cycle cannot exhaust the stack.
    #[must_use]
    pub fn validate(&self) -> DlgValidation {
        let mut v = DlgValidation::default();
        let (ne, nr) = (self.entries.len(), self.replies.len());

        // Starting list: links into the entry list.
        let mut starts: Vec<usize> = Vec::new();
        for (i, l) in self.starting.iter().enumerate() {
            v.links_checked += 1;
            match link_target(l, ne) {
                Ok(t) => {
                    v.links_in_range += 1;
                    starts.push(t);
                }
                Err(kind) => v.issues.push(DlgIssue {
                    site: DlgSite::node(DlgPlace::Start, i),
                    kind,
                }),
            }
        }

        // Nodes: links into the other list, and wrong-kind lists.
        for (place, nodes, target_len) in [
            (DlgPlace::Entry, &self.entries, nr),
            (DlgPlace::Reply, &self.replies, ne),
        ] {
            for (i, n) in nodes.iter().enumerate() {
                v.nodes_checked += 1;
                let (proper, wrong) = if place == DlgPlace::Entry {
                    (&n.reply_links, &n.entry_links)
                } else {
                    (&n.entry_links, &n.reply_links)
                };
                if wrong.as_ref().is_some_and(|l| !l.is_empty()) {
                    v.issues.push(DlgIssue {
                        site: DlgSite::node(place, i),
                        kind: DlgIssueKind::WrongLinkList,
                    });
                }
                for (j, l) in proper.iter().flatten().enumerate() {
                    v.links_checked += 1;
                    match link_target(l, target_len) {
                        Ok(_) => v.links_in_range += 1,
                        Err(kind) => v.issues.push(DlgIssue {
                            site: DlgSite::link(place, i, j),
                            kind,
                        }),
                    }
                }
            }
        }

        self.walk(&starts, &mut v);
        v
    }

    /// Reachability and back edges, from the (valid) start entries.
    fn walk(&self, starts: &[usize], v: &mut DlgValidation) {
        let (ne, nr) = (self.entries.len(), self.replies.len());
        // Node ids: entries 0..ne, replies ne..ne+nr.
        let total = ne.saturating_add(nr);
        let mut state = vec![0u8; total]; // 0 unseen, 1 on the path, 2 done
        let children = |id: usize| -> Vec<usize> {
            let (place, idx, base, len) = if id < ne {
                (DlgPlace::Entry, id, ne, nr)
            } else {
                (DlgPlace::Reply, id - ne, 0, ne)
            };
            self.onward_links(place, idx)
                .iter()
                .filter_map(|l| link_target(l, len).ok())
                .map(|t| {
                    if place == DlgPlace::Entry {
                        base + t
                    } else {
                        t
                    }
                })
                .collect()
        };
        for &start in starts {
            if state[start] != 0 {
                continue;
            }
            let mut stack: Vec<(usize, Vec<usize>, usize)> = Vec::new();
            state[start] = 1;
            stack.push((start, children(start), 0));
            while let Some(top) = stack.last_mut() {
                if top.2 < top.1.len() {
                    let next = top.1[top.2];
                    top.2 += 1;
                    match state[next] {
                        0 => {
                            state[next] = 1;
                            let kids = children(next);
                            stack.push((next, kids, 0));
                        }
                        1 => v.back_edges += 1,
                        _ => {}
                    }
                } else {
                    state[top.0] = 2;
                    stack.pop();
                }
            }
        }
        for (id, s) in state.iter().enumerate() {
            let reached = *s != 0;
            if id < ne {
                if reached {
                    v.reachable_entries += 1;
                } else {
                    v.unreachable_entries.push(id);
                }
            } else if reached {
                v.reachable_replies += 1;
            } else {
                v.unreachable_replies.push(id - ne);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// References to other resources
// ---------------------------------------------------------------------------

/// What a script reference is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum ScriptRole {
    /// `EndConversation`.
    EndConversation,
    /// `EndConverAbort`.
    EndAbort,
    /// A node's `Script` (an action).
    NodeAction,
    /// A node link's `Active` (a condition).
    LinkCondition,
    /// A starting-list link's `Active` (a condition).
    StartCondition,
}

/// A script named by a conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScriptRef<'a> {
    /// Where it is named.
    pub site: DlgSite,
    /// What it is for.
    pub role: ScriptRole,
    /// The (non-empty) resref.
    pub resref: &'a ResRef,
}

/// What a sound reference is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum SoundRole {
    /// `VO_ResRef`: the line's voice-over.
    VoiceOver,
    /// `Sound`: a sound effect.
    Effect,
}

/// A sound named by a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SoundRef<'a> {
    /// The node.
    pub site: DlgSite,
    /// What it is for.
    pub role: SoundRole,
    /// The (non-empty) resref.
    pub resref: &'a ResRef,
}

/// A talk-table reference in a node's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StrRefRef {
    /// The node.
    pub site: DlgSite,
    /// The reference (never `0xFFFFFFFF`, which is "none").
    pub strref: u32,
}

/// A journal reference made by a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuestRef<'a> {
    /// The node.
    pub site: DlgSite,
    /// The (non-empty) category tag from `Quest`.
    pub tag: &'a str,
    /// `QuestEntry`, if present.
    pub entry: Option<u32>,
}

fn non_empty(r: Option<&ResRef>) -> Option<&ResRef> {
    r.filter(|r| !r.is_empty())
}

impl Dlg {
    /// Every script the conversation names, empty names skipped: end
    /// scripts, node actions, link and starting conditions.
    #[must_use]
    pub fn script_refs(&self) -> Vec<ScriptRef<'_>> {
        let mut out = Vec::new();
        let head = DlgSite::header();
        for (role, r) in [
            (ScriptRole::EndConversation, &self.header.end_conversation),
            (ScriptRole::EndAbort, &self.header.end_conver_abort),
        ] {
            if let Some(resref) = non_empty(r.as_ref()) {
                out.push(ScriptRef {
                    site: head,
                    role,
                    resref,
                });
            }
        }
        for (i, l) in self.starting.iter().enumerate() {
            for resref in [&l.active, &l.active2]
                .into_iter()
                .filter_map(|r| non_empty(r.as_ref()))
            {
                out.push(ScriptRef {
                    site: DlgSite::node(DlgPlace::Start, i),
                    role: ScriptRole::StartCondition,
                    resref,
                });
            }
        }
        for place in [DlgPlace::Entry, DlgPlace::Reply] {
            for (i, n) in self.nodes(place).iter().enumerate() {
                for resref in [&n.script, &n.script2]
                    .into_iter()
                    .filter_map(|r| non_empty(r.as_ref()))
                {
                    out.push(ScriptRef {
                        site: DlgSite::node(place, i),
                        role: ScriptRole::NodeAction,
                        resref,
                    });
                }
                let links = n.reply_links.iter().chain(n.entry_links.iter()).flatten();
                for (j, l) in links.enumerate() {
                    for resref in [&l.active, &l.active2]
                        .into_iter()
                        .filter_map(|r| non_empty(r.as_ref()))
                    {
                        out.push(ScriptRef {
                            site: DlgSite::link(place, i, j),
                            role: ScriptRole::LinkCondition,
                            resref,
                        });
                    }
                }
            }
        }
        out
    }

    /// Every voice-over and sound-effect resref, empty names skipped.
    #[must_use]
    pub fn sound_refs(&self) -> Vec<SoundRef<'_>> {
        let mut out = Vec::new();
        for place in [DlgPlace::Entry, DlgPlace::Reply] {
            for (i, n) in self.nodes(place).iter().enumerate() {
                for (role, r) in [
                    (SoundRole::VoiceOver, &n.vo_resref),
                    (SoundRole::Effect, &n.sound),
                ] {
                    if let Some(resref) = non_empty(r.as_ref()) {
                        out.push(SoundRef {
                            site: DlgSite::node(place, i),
                            role,
                            resref,
                        });
                    }
                }
            }
        }
        out
    }

    /// Every talk-table reference in node text.
    #[must_use]
    pub fn strref_refs(&self) -> Vec<StrRefRef> {
        let mut out = Vec::new();
        for place in [DlgPlace::Entry, DlgPlace::Reply] {
            for (i, n) in self.nodes(place).iter().enumerate() {
                if let Some(strref) = n.text.as_ref().and_then(|t| t.strref) {
                    out.push(StrRefRef {
                        site: DlgSite::node(place, i),
                        strref,
                    });
                }
            }
        }
        out
    }

    /// Nodes whose text has neither a talk-table reference nor an embedded
    /// substring (or has no `Text` field at all).
    #[must_use]
    pub fn empty_text_nodes(&self) -> Vec<DlgSite> {
        let mut out = Vec::new();
        for place in [DlgPlace::Entry, DlgPlace::Reply] {
            for (i, n) in self.nodes(place).iter().enumerate() {
                let empty = n
                    .text
                    .as_ref()
                    .is_none_or(|t| t.strref.is_none() && t.substrings.is_empty());
                if empty {
                    out.push(DlgSite::node(place, i));
                }
            }
        }
        out
    }

    /// Every node that names a journal category.
    #[must_use]
    pub fn quest_refs(&self) -> Vec<QuestRef<'_>> {
        let mut out = Vec::new();
        for place in [DlgPlace::Entry, DlgPlace::Reply] {
            for (i, n) in self.nodes(place).iter().enumerate() {
                if let Some(tag) = n.quest.as_deref().filter(|t| !t.is_empty()) {
                    out.push(QuestRef {
                        site: DlgSite::node(place, i),
                        tag,
                        entry: n.quest_entry,
                    });
                }
            }
        }
        out
    }

    /// Every field anomaly in the conversation, with its site, in a stable
    /// order.
    #[must_use]
    pub fn anomalies(&self) -> Vec<(DlgSite, &crate::gffview::FieldAnomaly)> {
        let mut out = Vec::new();
        let head = DlgSite::header();
        out.extend(self.extra.anomalies.iter().map(|a| (head, a)));
        for (i, l) in self.starting.iter().enumerate() {
            let site = DlgSite::node(DlgPlace::Start, i);
            out.extend(l.extra.anomalies.iter().map(|a| (site, a)));
        }
        for (i, d) in self.stunts.iter().enumerate() {
            let site = DlgSite::node(DlgPlace::Stunt, i);
            out.extend(d.extra.anomalies.iter().map(|a| (site, a)));
        }
        for place in [DlgPlace::Entry, DlgPlace::Reply] {
            for (i, n) in self.nodes(place).iter().enumerate() {
                let site = DlgSite::node(place, i);
                out.extend(n.extra.anomalies.iter().map(|a| (site, a)));
                out.extend(
                    n.anims
                        .iter()
                        .flat_map(|a| a.extra.anomalies.iter())
                        .map(|a| (site, a)),
                );
                let links = n.reply_links.iter().chain(n.entry_links.iter()).flatten();
                for (j, l) in links.enumerate() {
                    let lsite = DlgSite::link(place, i, j);
                    out.extend(l.extra.anomalies.iter().map(|a| (lsite, a)));
                }
            }
        }
        out
    }

    /// Count of unknown fields per (struct kind, label), for a survey.
    /// Kinds: `root`, `start`, `stunt`, `entry`, `reply`, `anim`, `link`.
    #[must_use]
    pub fn unmodelled_counts(&self) -> std::collections::BTreeMap<(&'static str, String), usize> {
        let mut m = std::collections::BTreeMap::new();
        let mut add = |kind: &'static str, x: &Extra| {
            for f in &x.fields {
                if EDITOR_LABELS.contains(&f.label.as_str()) {
                    continue;
                }
                *m.entry((kind, f.label.clone())).or_insert(0) += 1;
            }
        };
        add("root", &self.extra);
        self.starting.iter().for_each(|l| add("start", &l.extra));
        self.stunts.iter().for_each(|d| add("stunt", &d.extra));
        for (kind, nodes) in [("entry", &self.entries), ("reply", &self.replies)] {
            for n in nodes {
                add(kind, &n.extra);
                n.anims.iter().for_each(|a| add("anim", &a.extra));
                for l in n.reply_links.iter().chain(n.entry_links.iter()).flatten() {
                    add("link", &l.extra);
                }
            }
        }
        m
    }

    /// Distinct labels in the unknown-field storage of every struct, for a
    /// survey of what the typed view does not model. Sorted.
    #[must_use]
    pub fn unmodelled_labels(&self) -> BTreeSet<String> {
        let mut set = BTreeSet::new();
        let mut add = |x: &Extra| {
            set.extend(
                x.fields
                    .iter()
                    .filter(|f| !EDITOR_LABELS.contains(&f.label.as_str()))
                    .map(|f| f.label.clone()),
            );
        };
        add(&self.extra);
        self.starting.iter().for_each(|l| add(&l.extra));
        self.stunts.iter().for_each(|d| add(&d.extra));
        for n in self.entries.iter().chain(&self.replies) {
            add(&n.extra);
            n.anims.iter().for_each(|a| add(&a.extra));
            for l in n.reply_links.iter().chain(n.entry_links.iter()).flatten() {
                add(&l.extra);
            }
        }
        set
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loc(strref: u32) -> LocString {
        LocString {
            strref: Some(strref),
            substrings: Vec::new(),
        }
    }

    fn link(index: u32, active: &str) -> DlgLink {
        DlgLink {
            index: Some(index),
            active: Some(ResRef::new(active)),
            is_child: Some(0),
            ..DlgLink::default()
        }
    }

    fn entry(strref: u32, replies: Vec<DlgLink>) -> DlgNode {
        DlgNode {
            speaker: Some(String::new()),
            text: Some(loc(strref)),
            reply_links: Some(replies),
            ..DlgNode::default()
        }
    }

    fn reply(strref: u32, entries: Vec<DlgLink>) -> DlgNode {
        DlgNode {
            text: Some(loc(strref)),
            entry_links: Some(entries),
            ..DlgNode::default()
        }
    }

    /// start -> e0 -> r0 -> e1 ; e2 and r1 are not reachable.
    fn sample() -> Dlg {
        Dlg {
            struct_id: u32::MAX,
            header: DlgHeader {
                delay_entry: Some(0),
                end_conversation: Some(ResRef::new("end_conv")),
                end_conver_abort: Some(ResRef::new("")),
                skippable: Some(1),
                vo_id: Some("vo_".into()),
                ..DlgHeader::default()
            },
            entries: vec![
                entry(10, vec![link(0, "cond_a")]),
                entry(11, vec![]),
                entry(12, vec![link(1, "")]),
            ],
            replies: vec![reply(20, vec![link(1, "")]), reply(21, vec![])],
            starting: vec![link(0, "start_cond")],
            stunts: vec![DlgStunt {
                participant: Some("tag".into()),
                stunt_model: Some(ResRef::new("stuntmdl")),
                ..DlgStunt::default()
            }],
            extra: Extra::default(),
        }
    }

    /// A KotOR II style conversation built field by field (no game data).
    fn k2_gff() -> Gff {
        let int = |l: &str, v: i32| Field::new(l, Value::Int(v));
        let mut link = Struct::new(0);
        link.push("Index", Value::Dword(0));
        link.push("Active", Value::ResRef(ResRef::new("cond_a")));
        link.push("Not", Value::Byte(1));
        link.push("Active2", Value::ResRef(ResRef::new("cond_b")));
        link.push("Not2", Value::Byte(0));
        link.push("Logic", Value::Int(1));
        for (i, l) in ["Param1", "Param2", "Param3", "Param4", "Param5"]
            .iter()
            .enumerate()
        {
            link.fields.push(int(l, i as i32 + 1));
        }
        link.push("ParamStrA", Value::ExoString("sa".into()));
        link.fields.push(int("Param1b", 11));
        link.fields.push(int("Param3b", 13));
        link.push("ParamStrB", Value::ExoString("sb".into()));
        let mut node = Struct::new(0);
        node.push("Script", Value::ResRef(ResRef::new("act_a")));
        node.push("Script2", Value::ResRef(ResRef::new("act_b")));
        node.fields.push(int("ActionParam2", 22));
        node.push("ActionParamStrA", Value::ExoString("na".into()));
        node.fields.push(int("ActionParam5b", 55));
        node.push("ActionParamStrB", Value::ExoString("nb".into()));
        for l in ["NodeUnskippable", "Emotion", "FacialAnim", "AlienRaceNode"] {
            node.fields.push(int(l, 3));
        }
        node.fields.push(int("PostProcNode", 4));
        node.push("Changed", Value::Byte(0));
        node.push("NodeID", Value::Int(9));
        node.push("RepliesList", Value::List(vec![link.clone()]));
        let mut reply = Struct::new(0);
        reply.push("EntriesList", Value::List(vec![]));
        let mut root = Struct::new(u32::MAX);
        root.fields.push(int("AlienRaceOwner", 0));
        root.fields.push(int("PostProcOwner", 0));
        root.push("EditorInfo", Value::ExoString("x".into()));
        root.push("EntryList", Value::List(vec![node]));
        root.push("ReplyList", Value::List(vec![reply]));
        root.push("StartingList", Value::List(vec![link]));
        Gff {
            file_type: FileType::from_tag(FILE_TYPE_TAG).unwrap(),
            root,
        }
    }

    #[test]
    fn kotor2_fields_are_modelled_and_round_trip() {
        let gff = k2_gff();
        let d = Dlg::from_gff(&gff).unwrap();
        // Only the editor bookkeeping stays in `Extra`, and it is not counted.
        assert!(d.unmodelled_labels().is_empty());
        assert!(d.anomalies().is_empty());
        assert!(d.unmodelled_counts().is_empty());
        let l = &d.starting[0];
        assert_eq!(l.active2.as_ref().map(ResRef::as_str), Some("cond_b"));
        assert_eq!((l.not, l.not2, l.logic), (Some(1), Some(0), Some(1)));
        assert_eq!(l.params.values(), [1, 2, 3, 4, 5]);
        assert_eq!(l.params.string(), "sa");
        assert_eq!(l.params2.values(), [11, 0, 13, 0, 0]);
        assert_eq!(l.params2.string(), "sb");
        let n = &d.entries[0];
        assert_eq!(n.script2.as_ref().map(ResRef::as_str), Some("act_b"));
        assert_eq!(n.script_params.values(), [0, 22, 0, 0, 0]);
        assert_eq!(n.script_params.string(), "na");
        assert_eq!(n.script2_params.values(), [0, 0, 0, 0, 55]);
        assert_eq!(n.script2_params.string(), "nb");
        assert_eq!(n.node_unskippable, Some(3));
        assert_eq!(n.post_proc_node, Some(4));
        assert_eq!(d.header.alien_race_owner, Some(0));
        assert!(n.extra.get("NodeID").is_some());
        assert!(d.extra.get("EditorInfo").is_some());
        // The reply-link inside the entry parsed the same way.
        let inner = &n.reply_links.as_ref().unwrap()[0];
        assert_eq!(inner.params2.values(), [11, 0, 13, 0, 0]);
        // Written back, nothing is lost and the types are the files' own.
        let back = Dlg::from_gff(&d.to_gff()).unwrap();
        assert_eq!(back, d);
        let again = d.to_gff();
        let labels = |g: &Gff| {
            let mut n = BTreeSet::new();
            fn walk(s: &Struct, n: &mut BTreeSet<(String, &'static str)>) {
                for f in &s.fields {
                    n.insert((f.label.clone(), f.value.field_type().name()));
                }
                for f in &s.fields {
                    match &f.value {
                        Value::Struct(c) => walk(c, n),
                        Value::List(items) => items.iter().for_each(|c| walk(c, n)),
                        _ => {}
                    }
                }
            }
            walk(&g.root, &mut n);
            n
        };
        assert!(labels(&gff).is_subset(&labels(&again)));
    }

    #[test]
    fn script_refs_name_the_second_scripts_too() {
        let d = Dlg::from_gff(&k2_gff()).unwrap();
        let names: Vec<&str> = d.script_refs().iter().map(|r| r.resref.as_str()).collect();
        for want in ["cond_a", "cond_b", "act_a", "act_b"] {
            assert!(names.contains(&want), "{want} missing in {names:?}");
        }
    }

    #[test]
    fn a_kotor1_file_has_no_k2_fields() {
        let d = sample();
        let back = Dlg::parse(&d.to_bytes().unwrap()).unwrap();
        assert_eq!(back, d);
        for n in back.entries.iter().chain(&back.replies) {
            assert!(n.script2.is_none() && n.script_params.is_empty());
            assert!(n.script2_params.is_empty() && n.node_unskippable.is_none());
        }
        let l = &back.starting[0];
        assert!(l.active2.is_none() && l.not.is_none() && l.logic.is_none());
        assert!(l.params.is_empty() && l.params2.is_empty());
        assert!(back.unmodelled_labels().is_empty());
    }

    #[test]
    fn a_param_of_the_wrong_type_is_kept_with_an_anomaly() {
        let mut gff = k2_gff();
        for f in &mut gff.root.fields {
            if let ("StartingList", Value::List(items)) = (f.label.as_str(), &mut f.value) {
                items[0].fields.retain(|f| f.label != "Param2");
                items[0].push("Param2", Value::ExoString("oops".into()));
            }
        }
        let d = Dlg::from_gff(&gff).unwrap();
        assert_eq!(d.starting[0].params.ints[1], None);
        assert!(d.starting[0].extra.get("Param2").is_some());
        assert!(!d.anomalies().is_empty());
    }

    #[test]
    fn typed_view_round_trips_through_gff_bytes() {
        let mut d = sample();
        d.entries[0].vo_resref = Some(ResRef::new("vo_0"));
        d.entries[0].quest = Some("q_tag".into());
        d.entries[0].quest_entry = Some(3);
        d.entries[0].plot_xp_percentage = Some(1.5);
        d.entries[0].anims = vec![DlgAnim {
            participant: Some("p".into()),
            animation: Some(7),
            ..DlgAnim::default()
        }];
        d.entries[0]
            .extra
            .fields
            .push(Field::new("K2Only", Value::ResRef(ResRef::new("k2_only"))));
        let bytes = d.to_bytes().unwrap();
        let back = Dlg::parse(&bytes).unwrap();
        assert_eq!(back.entries.len(), 3);
        assert_eq!(back.entries[0].quest.as_deref(), Some("q_tag"));
        assert_eq!(back.entries[0].anims.len(), 1);
        assert!(back.entries[0].extra.get("K2Only").is_some());
        assert_eq!(back.to_bytes().unwrap(), bytes);
        assert_eq!(back, d);
    }

    #[test]
    fn the_two_hiding_bytes_read_write_and_default_to_absent() {
        // Absent in a file without them (ADR-0018 amendment 4).
        let d = sample();
        assert_eq!(d.header.unequip_items, None);
        assert_eq!(d.header.unequip_h_item, None);
        let back = Dlg::parse(&d.to_bytes().unwrap()).unwrap();
        assert_eq!(back.header.unequip_items, None);
        assert_eq!(back.header.unequip_h_item, None);
        // Each byte is read under its own label and neither stands in for the other.
        for (items, head) in [(Some(1), None), (None, Some(1)), (Some(0), Some(1))] {
            let mut d = sample();
            d.header.unequip_items = items;
            d.header.unequip_h_item = head;
            let bytes = d.to_bytes().unwrap();
            let back = Dlg::parse(&bytes).unwrap();
            assert_eq!(back.header.unequip_items, items);
            assert_eq!(back.header.unequip_h_item, head);
            assert_eq!(back.to_bytes().unwrap(), bytes);
        }
        // A hand-built root with only UnequipHItem sets only that field.
        let mut gff = Gff::new(FileType::from_tag("DLG ").unwrap());
        gff.root.push("UnequipHItem", Value::Byte(1));
        let d = Dlg::from_gff(&gff).unwrap();
        assert_eq!(d.header.unequip_h_item, Some(1));
        assert_eq!(d.header.unequip_items, None);
    }

    #[test]
    fn stunt_actors_are_staged_with_an_animated_cut_or_a_camera_model() {
        let header = |cut: Option<u8>, camera: Option<&str>| DlgHeader {
            animated_cut: cut,
            camera_model: camera.map(ResRef::new),
            ..DlgHeader::default()
        };
        assert!(!header(None, None).stages_stunt_actors());
        assert!(!header(Some(0), None).stages_stunt_actors());
        assert!(!header(Some(0), Some("")).stages_stunt_actors());
        assert!(!header(None, Some("   ")).stages_stunt_actors());
        assert!(header(Some(1), None).stages_stunt_actors());
        assert!(header(Some(1), Some("cam")).stages_stunt_actors());
        // A camera model alone stages them (AnimatedCut 0 or absent).
        assert!(header(Some(0), Some("cam")).stages_stunt_actors());
        assert!(header(None, Some("cam")).stages_stunt_actors());
    }

    #[test]
    fn stunt_actors_without_either_flag_are_staged_when_every_stunt_model_is_in_area_space() {
        let dlg = |cut: Option<u8>, models: &[&str]| Dlg {
            header: DlgHeader {
                animated_cut: cut,
                ..DlgHeader::default()
            },
            stunts: models
                .iter()
                .map(|m| DlgStunt {
                    participant: Some("actor".into()),
                    stunt_model: Some(ResRef::new(m)),
                    ..DlgStunt::default()
                })
                .collect(),
            ..Dlg::default()
        };
        let area = |m: &str| m == "area_a" || m == "area_b";
        assert!(dlg(Some(0), &["area_a"]).stages_stunt_actors_with(area));
        assert!(dlg(None, &["Area_A", "area_b"]).stages_stunt_actors_with(area));
        assert!(!dlg(Some(0), &["area_a", "origin"]).stages_stunt_actors_with(area));
        assert!(!dlg(Some(0), &[]).stages_stunt_actors_with(|_| true));
        assert!(!dlg(Some(0), &["  "]).stages_stunt_actors_with(|_| true));
        // The header flag wins without looking at a model.
        assert!(dlg(Some(1), &["origin"]).stages_stunt_actors_with(|_| false));
    }

    #[test]
    fn rejects_other_file_types_and_non_list_node_lists() {
        let gff = Gff::new(FileType::from_tag("UTC ").unwrap());
        assert!(matches!(
            Dlg::from_gff(&gff),
            Err(DlgError::WrongFileType(t)) if t == "UTC "
        ));
        let mut gff = Gff::new(FileType::from_tag("DLG ").unwrap());
        gff.root.push("EntryList", Value::Byte(1));
        assert_eq!(Dlg::from_gff(&gff), Err(DlgError::NotAList("EntryList")));
        assert!(matches!(
            Dlg::parse(b"not a gff at all"),
            Err(DlgError::Gff(_))
        ));
    }

    #[test]
    fn unknown_wrong_typed_and_duplicate_fields_are_kept() {
        let mut gff = sample().to_gff();
        gff.root.push("Mystery", Value::Dword(5));
        gff.root.fields.retain(|f| f.label != "Skippable");
        gff.root.push("Skippable", Value::ExoString("no".into()));
        gff.root.push("Skippable", Value::Byte(0));
        gff.root.push("Skippable", Value::Byte(1));
        // A byte stored as a WORD is fine; a value out of range is not.
        gff.root.fields.retain(|f| f.label != "DelayEntry");
        gff.root.push("DelayEntry", Value::Word(9));
        gff.root.push("NumWords", Value::Int(-1));
        let d = Dlg::from_gff(&gff).unwrap();
        assert_eq!(d.header.delay_entry, Some(9));
        assert_eq!(d.header.skippable, Some(0), "first well-typed value wins");
        assert_eq!(d.header.num_words, None, "negative does not fit u32");
        assert!(d.extra.get("Mystery").is_some());
        let kinds: Vec<_> = d
            .anomalies()
            .iter()
            .map(|(_, a)| (a.label.clone(), a.kind))
            .collect();
        assert!(kinds.contains(&("Skippable".into(), crate::gffview::AnomalyKind::WrongType)));
        assert!(kinds.contains(&("Skippable".into(), crate::gffview::AnomalyKind::Duplicate)));
        assert!(kinds.contains(&("NumWords".into(), crate::gffview::AnomalyKind::WrongType)));
        assert!(d.unmodelled_labels().contains("Mystery"));
    }

    #[test]
    fn validate_counts_reachability_and_finds_no_issues() {
        let d = sample();
        let v = d.validate();
        assert!(v.issues.is_empty(), "{:?}", v.issues);
        assert_eq!(v.links_checked, 4);
        assert_eq!(v.links_in_range, 4);
        assert_eq!(v.reachable_entries, 2);
        assert_eq!(v.reachable_replies, 1);
        assert_eq!(v.unreachable_entries, vec![2]);
        assert_eq!(v.unreachable_replies, vec![1]);
        assert_eq!(v.back_edges, 0);
    }

    #[test]
    fn bad_indices_are_issues_not_panics() {
        let mut d = sample();
        d.starting.push(link(99, ""));
        d.entries[1].reply_links = Some(vec![link(2, ""), link(u32::MAX, "")]);
        d.replies[1].entry_links = Some(vec![DlgLink::default()]);
        let v = d.validate();
        assert_eq!(v.out_of_range(), 3);
        assert!(v.issues.contains(&DlgIssue {
            site: DlgSite::node(DlgPlace::Start, 1),
            kind: DlgIssueKind::LinkOutOfRange { index: 99, len: 3 },
        }));
        assert!(v.issues.contains(&DlgIssue {
            site: DlgSite::link(DlgPlace::Reply, 1, 0),
            kind: DlgIssueKind::LinkWithoutIndex,
        }));
        assert_eq!(v.links_checked, v.links_in_range + 4);
        // Bad links are not followed: nothing new became reachable.
        assert_eq!(v.reachable_entries, 2);
    }

    #[test]
    fn links_to_the_wrong_kind_of_list_are_flagged() {
        let mut d = sample();
        // An entry that carries an EntriesList, a reply with a RepliesList.
        d.entries[1].entry_links = Some(vec![link(0, "")]);
        d.replies[1].reply_links = Some(vec![link(0, "")]);
        // An empty wrong-kind list is harmless.
        d.entries[2].entry_links = Some(vec![]);
        let v = d.validate();
        assert_eq!(v.wrong_link_lists(), 2);
        assert!(v.issues.contains(&DlgIssue {
            site: DlgSite::node(DlgPlace::Entry, 1),
            kind: DlgIssueKind::WrongLinkList,
        }));
        // The wrong list is not followed.
        assert_eq!(v.reachable_replies, 1);
    }

    #[test]
    fn cycles_are_counted_and_do_not_hang() {
        let mut d = sample();
        // e0 -> r0 -> e0 (cycle) and e0 -> r0 twice.
        d.replies[0].entry_links = Some(vec![link(0, "")]);
        d.entries[0].reply_links = Some(vec![link(0, ""), link(0, "")]);
        let v = d.validate();
        assert_eq!(v.back_edges, 1);
        assert_eq!(v.reachable_entries, 1);
        assert_eq!(v.reachable_replies, 1);
        // A self loop.
        d.entries[1].reply_links = Some(vec![]);
        d.starting.push(link(1, ""));
        d.replies[1].entry_links = Some(vec![link(1, "")]);
        d.entries[1].reply_links = Some(vec![link(1, "")]);
        let v = d.validate();
        assert_eq!(v.back_edges, 2);
    }

    #[test]
    fn a_long_chain_does_not_overflow_the_stack() {
        let mut d = Dlg::default();
        let n: u32 = 20_000;
        for i in 0..n {
            d.entries.push(entry(i, vec![link(i, "")]));
            d.replies.push(reply(i, vec![link((i + 1) % n, "")]));
        }
        d.starting.push(link(0, ""));
        let v = d.validate();
        assert_eq!(v.reachable_entries, n as usize);
        assert_eq!(v.back_edges, 1);
    }

    #[test]
    fn references_are_listed_without_empty_names() {
        let mut d = sample();
        d.entries[0].script = Some(ResRef::new("act_a"));
        d.entries[0].vo_resref = Some(ResRef::new("vo_a"));
        d.entries[0].sound = Some(ResRef::new(""));
        d.replies[0].quest = Some("q".into());
        d.replies[0].quest_entry = Some(2);
        d.entries[1].text = Some(LocString::default());
        d.replies[1].text = None;
        let scripts: Vec<(String, ScriptRole)> = d
            .script_refs()
            .iter()
            .map(|r| (r.resref.as_str().to_owned(), r.role))
            .collect();
        assert_eq!(
            scripts,
            vec![
                ("end_conv".into(), ScriptRole::EndConversation),
                ("start_cond".into(), ScriptRole::StartCondition),
                ("act_a".into(), ScriptRole::NodeAction),
                ("cond_a".into(), ScriptRole::LinkCondition),
            ]
        );
        let sounds = d.sound_refs();
        assert_eq!(sounds.len(), 1);
        assert_eq!(sounds[0].role, SoundRole::VoiceOver);
        assert_eq!(d.strref_refs().len(), 3, "e0, e2, r0 have a strref");
        assert_eq!(
            d.empty_text_nodes(),
            vec![
                DlgSite::node(DlgPlace::Entry, 1),
                DlgSite::node(DlgPlace::Reply, 1)
            ]
        );
        let q = d.quest_refs();
        assert_eq!(q.len(), 1);
        assert_eq!((q[0].tag, q[0].entry), ("q", Some(2)));
        assert_eq!(q[0].site.to_string(), "reply 0");
    }

    #[test]
    fn site_display_has_names_and_indices_only() {
        assert_eq!(DlgSite::header().to_string(), "header");
        assert_eq!(
            DlgSite::link(DlgPlace::Entry, 12, 3).to_string(),
            "entry 12 link 3"
        );
        assert_eq!(DlgSite::node(DlgPlace::Start, 1).to_string(), "start 1");
    }
}

#[cfg(test)]
mod property_tests {
    use super::*;
    use crate::gffview::arbitrary;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        /// Any tree: the view reads it or returns an error, validation and
        /// the reference lists never panic, and a view always writes back.
        #[test]
        fn random_trees_never_panic(gff in arbitrary::gff("DLG ")) {
            if let Ok(d) = Dlg::from_gff(&gff) {
                let v = d.validate();
                prop_assert_eq!(
                    v.reachable_entries + v.unreachable_entries.len(),
                    d.entries.len()
                );
                prop_assert_eq!(
                    v.reachable_replies + v.unreachable_replies.len(),
                    d.replies.len()
                );
                prop_assert!(v.links_in_range <= v.links_checked);
                let _ = (d.script_refs(), d.sound_refs(), d.strref_refs());
                let _ = (d.quest_refs(), d.empty_text_nodes(), d.anomalies());
                let _ = d.unmodelled_labels();
                if let Ok(bytes) = d.to_bytes() {
                    prop_assert!(Dlg::parse(&bytes).is_ok());
                }
            }
        }

        /// Arbitrary bytes are an error or a view, never a panic.
        #[test]
        fn arbitrary_bytes_never_panic(data in proptest::collection::vec(any::<u8>(), 0..512)) {
            let _ = Dlg::parse(&data);
        }

        /// Single-byte mutations of a valid file never panic.
        #[test]
        fn mutated_valid_files_never_panic(pos in 0usize..4096, byte in any::<u8>()) {
            let mut d = Dlg::default();
            d.entries.push(DlgNode {
                text: Some(LocString { strref: Some(5), substrings: Vec::new() }),
                reply_links: Some(vec![DlgLink { index: Some(0), ..DlgLink::default() }]),
                ..DlgNode::default()
            });
            d.replies.push(DlgNode { entry_links: Some(Vec::new()), ..DlgNode::default() });
            d.starting.push(DlgLink { index: Some(0), ..DlgLink::default() });
            let mut bytes = d.to_bytes().expect("writable");
            let at = pos % bytes.len();
            bytes[at] = byte;
            if let Ok(d) = Dlg::parse(&bytes) {
                let _ = d.validate();
            }
        }
    }
}
