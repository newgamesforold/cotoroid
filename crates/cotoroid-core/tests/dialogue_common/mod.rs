// SPDX-License-Identifier: GPL-3.0-or-later

//! Synthetic conversations for the dialogue tests (ADR-0018): a small DLG
//! builder over the typed view (`Dlg::to_bytes`), PCM WAV headers, a talk
//! table, and helpers to run the synthetic module and read its dialogue
//! events. Nothing here comes from game content.

#![allow(dead_code, unreachable_pub)]

use cotoroid_core::script::ScriptMode;
use cotoroid_core::{Command, CommandId, LoadedModule, World};
use cotoroid_formats::dlg::{Dlg, DlgLink, DlgNode};
use cotoroid_formats::gff::{LocString, LocSubstring, ResRef};
use cotoroid_protocol::{
    CommandOutcome, CoreCommand, CoreEvent, DialogueNodeId, EntityId, RejectReason, WorldSnapshot,
};

use crate::scripts_common::{St, TestModule, act, call, d, h, s, tag};

/// The synthetic conversation's resref.
pub const DLG: &str = "syn_dlg";

/// A talk-table text reference.
pub fn strref(n: u32) -> Option<LocString> {
    Some(LocString {
        strref: Some(n),
        substrings: Vec::new(),
    })
}

/// Embedded text (no talk-table reference).
pub fn embedded(text: &str) -> Option<LocString> {
    Some(LocString {
        strref: None,
        substrings: vec![LocSubstring {
            id: 0,
            text: text.to_owned(),
        }],
    })
}

/// A link to `index`, without a condition.
pub fn link(index: u32) -> DlgLink {
    DlgLink {
        index: Some(index),
        ..DlgLink::default()
    }
}

/// A link to `index` guarded by condition script `cond`.
pub fn cond_link(index: u32, cond: &str) -> DlgLink {
    DlgLink {
        index: Some(index),
        active: Some(ResRef::new(cond)),
        ..DlgLink::default()
    }
}

/// An entry with a text and reply links.
pub fn entry(text: Option<LocString>, replies: Vec<DlgLink>) -> DlgNode {
    DlgNode {
        text,
        reply_links: Some(replies),
        ..DlgNode::default()
    }
}

/// A reply with a text and entry links.
pub fn reply(text: Option<LocString>, entries: Vec<DlgLink>) -> DlgNode {
    DlgNode {
        text,
        entry_links: Some(entries),
        ..DlgNode::default()
    }
}

/// A conversation with `entries`, `replies` and a starting list.
pub fn conversation(entries: Vec<DlgNode>, replies: Vec<DlgNode>, starting: Vec<DlgLink>) -> Dlg {
    Dlg {
        entries,
        replies,
        starting,
        ..Dlg::default()
    }
}

/// The two-entry shape most tests use: entry 0 offers replies 0 and 1;
/// reply 0 leads to entry 1 (which ends the conversation), reply 1 ends it.
pub fn two_step() -> Dlg {
    conversation(
        vec![
            entry(strref(10), vec![link(0), link(1)]),
            entry(strref(11), vec![]),
        ],
        vec![reply(strref(20), vec![link(1)]), reply(strref(21), vec![])],
        vec![link(0)],
    )
}

/// The bytes of a conversation.
pub fn bytes(dlg: &Dlg) -> Vec<u8> {
    dlg.to_bytes().expect("dlg bytes")
}

/// A PCM WAV (mono, 8 kHz, 8 bit) of `ms` milliseconds.
pub fn wav(ms: u32) -> Vec<u8> {
    let rate: u32 = 8_000;
    let data_len = rate * ms / 1000;
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes()); // bytes per second
    out.extend_from_slice(&1u16.to_le_bytes()); // block align
    out.extend_from_slice(&8u16.to_le_bytes()); // bits
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.resize(out.len() + data_len as usize, 0x80);
    out
}

/// A module-load script that makes the creature start `dialogue` with the
/// player (`AssignCommand(creature, ActionStartConversation(PC, dlg))`),
/// where it stands: `bIgnoreStartRange` is set, so no test but the start
/// range's own waits for the creature to run up.
pub fn start_from_creature(dialogue: &str) -> Vec<St> {
    vec![d(
        "AssignCommand",
        vec![
            tag("SYN_CREATURE"),
            act(vec![d(
                "ActionStartConversation",
                vec![
                    call("GetFirstPC", vec![]),
                    s(dialogue),
                    crate::scripts_common::E::I(0),
                    crate::scripts_common::E::I(0),
                    crate::scripts_common::E::I(1),
                ],
            )]),
        ],
    )]
}

/// A condition script returning the value of global boolean `syn_flag`.
pub fn flag_condition() -> Vec<St> {
    vec![St::Local(call("GetGlobalBoolean", vec![s("syn_flag")]))]
}

/// A condition script returning `value`.
pub fn const_condition(value: i32) -> Vec<St> {
    vec![St::Local(crate::scripts_common::E::I(value))]
}

/// A script setting `syn_flag` to `value`.
pub fn set_flag(value: i32) -> Vec<St> {
    vec![d(
        "SetGlobalBoolean",
        vec![s("syn_flag"), crate::scripts_common::E::I(value)],
    )]
}

/// A test module with conversation `dlg` started by the creature at load.
pub fn module_with(dlg: &Dlg) -> TestModule {
    let mut m = TestModule::new();
    m.file(&format!("{DLG}.dlg"), bytes(dlg));
    m.script("syn_start", start_from_creature(DLG));
    m.on_module_load("syn_start");
    m
}

/// Loads strictly (an unimplemented routine aborts the script).
pub fn load(m: &TestModule) -> LoadedModule {
    m.load(ScriptMode::Strict)
}

/// The player.
pub fn player() -> EntityId {
    EntityId::new(h::PLAYER, 0)
}

/// The creature.
pub fn creature() -> EntityId {
    EntityId::new(h::CREATURE, 0)
}

/// Steps `n` ticks without commands, collecting events.
pub fn run(world: &mut World, n: u64) -> (Vec<CoreEvent>, WorldSnapshot) {
    let mut events = Vec::new();
    let mut snap = world.snapshot();
    for _ in 0..n {
        let (e, s) = world.step(&[]);
        events.extend(e);
        snap = s;
    }
    (events, snap)
}

/// Steps until a conversation awaits a reply (at most `limit` ticks).
pub fn until_awaiting(world: &mut World, limit: u64) -> (Vec<CoreEvent>, WorldSnapshot) {
    let mut events = Vec::new();
    let mut snap = world.snapshot();
    for _ in 0..limit {
        let (e, s) = world.step(&[]);
        events.extend(e);
        snap = s;
        if snap
            .dialogue
            .as_ref()
            .is_some_and(|d| d.phase == cotoroid_protocol::DialoguePhase::AwaitingReply)
        {
            break;
        }
    }
    (events, snap)
}

/// One command envelope.
pub fn cmd(id: u64, body: CoreCommand) -> Command {
    Command::new(CommandId(id), body)
}

/// `SelectReply` by the player.
pub fn select(node: DialogueNodeId, reply: u32) -> CoreCommand {
    CoreCommand::SelectReply {
        actor: player(),
        node,
        reply,
    }
}

/// The outcome of command `id` in `events`.
pub fn outcome(events: &[CoreEvent], id: u64) -> Option<CommandOutcome> {
    events.iter().find_map(|e| match e {
        CoreEvent::CommandResult { id: i, outcome, .. } if i.0 == id => Some(*outcome),
        _ => None,
    })
}

/// The rejection of command `id`, if it was rejected.
pub fn rejected(events: &[CoreEvent], id: u64) -> Option<RejectReason> {
    match outcome(events, id) {
        Some(CommandOutcome::Rejected(r)) => Some(r),
        _ => None,
    }
}

/// Entries entered, in order.
pub fn entries_entered(events: &[CoreEvent]) -> Vec<u32> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::DialogueNodeEntered { entry, .. } => Some(*entry),
            _ => None,
        })
        .collect()
}

/// The names of scripts run, in order.
pub fn scripts_run(events: &[CoreEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ScriptRan { script, .. } => Some(script.clone()),
            _ => None,
        })
        .collect()
}

/// The tick of the first event matching `f`.
pub fn tick_of(events: &[CoreEvent], f: impl Fn(&CoreEvent) -> bool) -> Option<u64> {
    events.iter().find(|e| f(e)).and_then(event_tick)
}

/// The tick of an event.
pub fn event_tick(e: &CoreEvent) -> Option<u64> {
    let v = serde_json::to_value(e).ok()?;
    let (_, body) = v.as_object()?.iter().next()?;
    body.get("tick")?.as_u64()
}
