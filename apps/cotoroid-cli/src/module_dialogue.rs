// SPDX-License-Identifier: GPL-3.0-or-later

//! Dialogue reports of `module run` and `content dialogue` (ADR-0018,
//! `specs/dialogue.md`).
//!
//! * `--reply TICK:NODE:IDX` words: explicit `SelectReply` commands for the
//!   leader (the way a frontend's script is replayed), and the words a
//!   `--dialogue-choose` run generated.
//! * `--dialogue-trace`: one line per dialogue event.
//! * The summary of every `module run`: counters, the final journal and the
//!   globals that changed.
//! * `content dialogue <module>`: the conversations a module can start.
//!
//! Output is ids, numbers, resref names, quest tags and global names. Never
//! text, token values or anything decoded from the talk table.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use anyhow::{Context, bail};
use cotoroid_core::dialogue::{DialogueLoadReport, DialogueStats, end_reason_name, timing_name};
use cotoroid_core::script::Globals;
use cotoroid_core::{AnsweredPrompt, DialogueLibrary, ScheduledCommand};
use cotoroid_protocol::{
    CommandId, ConditionFailure, CoreCommand, CoreEvent, DialogueKind, DialogueNodeId,
    DialogueRefusal, DialogueScript, DialogueStartSource, EntityId, JournalSource, ScriptSource,
};

/// Parses a `TICK:NODE:IDX` reply for `actor`: `NODE` is the node id of the
/// `DialogueNodeEntered` event (or the `node` of a `prompt` line), `IDX` the
/// 0-based index into the offered replies. The command id is a placeholder
/// until `cotoroid_core::number_commands` numbers the script.
///
/// # Errors
///
/// Malformed text or numbers that do not fit.
pub fn parse_reply(text: &str, actor: EntityId) -> anyhow::Result<ScheduledCommand> {
    let mut parts = text.split(':');
    let (Some(tick), Some(node), Some(index), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        bail!("expected TICK:NODE:IDX, got `{text}`");
    };
    let tick: u64 = tick
        .trim()
        .parse()
        .with_context(|| format!("`{tick}` is not a tick number"))?;
    let node: u64 = node
        .trim()
        .parse()
        .with_context(|| format!("`{node}` is not a node id"))?;
    let reply: u32 = index
        .trim()
        .parse()
        .with_context(|| format!("`{index}` is not a reply index (0-based)"))?;
    Ok(ScheduledCommand {
        tick,
        id: CommandId(0),
        command: CoreCommand::SelectReply {
            actor,
            node: DialogueNodeId(node),
            reply,
        },
    })
}

/// A `--skip-node TICK:NODE` word: the player cuts the line of NODE short.
pub fn parse_skip_node(text: &str, actor: EntityId) -> anyhow::Result<ScheduledCommand> {
    let Some((tick, node)) = text.split_once(':') else {
        bail!("expected TICK:NODE, got `{text}`");
    };
    let tick: u64 = tick
        .trim()
        .parse()
        .with_context(|| format!("`{tick}` is not a tick number"))?;
    let node: u64 = node
        .trim()
        .parse()
        .with_context(|| format!("`{node}` is not a node id"))?;
    Ok(ScheduledCommand {
        tick,
        id: CommandId(0),
        command: CoreCommand::SkipNode {
            actor,
            node: DialogueNodeId(node),
        },
    })
}

/// `TICK:NODE:IDX` words of the reply commands in `script`, each prefixed
/// with `--reply ` (so the line can be pasted into a command line).
#[must_use]
pub fn reply_words(script: &[ScheduledCommand]) -> String {
    script
        .iter()
        .filter_map(|c| match c.command {
            CoreCommand::SelectReply { node, reply, .. } => {
                Some(format!("--reply {}:{}:{}", c.tick, node.0, reply))
            }
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The `reply words` line and one `prompt` line per answered prompt of a
/// `--dialogue-choose` run.
#[must_use]
pub fn render_answers(generated: &[ScheduledCommand], prompts: &[AnsweredPrompt]) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "reply words ({}): {}",
        generated.len(),
        reply_words(generated)
    );
    for (k, p) in prompts.iter().enumerate() {
        let _ = writeln!(
            out,
            "prompt {k}: node {} offered {} chosen {} at tick {}",
            p.node.0, p.offered, p.chosen, p.tick
        );
    }
    out
}

fn entity(e: Option<EntityId>) -> String {
    e.map_or_else(|| "-".to_owned(), |e| format!("#{}", e.index))
}

fn object(o: &cotoroid_protocol::ScriptObject) -> String {
    crate::module_scripts::caller_label(o)
}

fn kind_name(k: DialogueKind) -> &'static str {
    match k {
        DialogueKind::Cinematic => "cinematic",
        DialogueKind::Computer => "computer",
        DialogueKind::Bark => "bark",
        _ => "other",
    }
}

fn refusal_name(r: DialogueRefusal) -> &'static str {
    match r {
        DialogueRefusal::Busy => "busy",
        DialogueRefusal::Missing => "missing",
        DialogueRefusal::NoParticipant => "no_participant",
        _ => "other",
    }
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

fn journal_source_name(s: JournalSource) -> &'static str {
    match s {
        JournalSource::Dialogue => "dialogue",
        JournalSource::Script => "script",
        _ => "other",
    }
}

fn script_role_name(r: DialogueScript) -> &'static str {
    match r {
        DialogueScript::Condition => "condition",
        DialogueScript::Node => "node",
        DialogueScript::End => "end",
        DialogueScript::Abort => "abort",
    }
}

fn start_source(s: &DialogueStartSource) -> String {
    match s {
        DialogueStartSource::Action { caller } => format!("action({})", object(caller)),
        DialogueStartSource::Begin {
            caller,
            in_dialog_hook,
        } => {
            let label = if *in_dialog_hook {
                "begin_hook"
            } else {
                "begin"
            };
            format!("{label}({})", object(caller))
        }
        _ => "other".to_owned(),
    }
}

/// One line per dialogue event (`--dialogue-trace`): ids, numbers, resref
/// names and quest tags. No text, no token values.
#[must_use]
pub fn render_trace(events: &[CoreEvent]) -> String {
    let mut out = String::new();
    for e in events {
        match e {
            CoreEvent::DialogueStarted {
                tick,
                conversation,
                dialogue,
                owner,
                listener,
                kind,
                source,
            } => {
                let _ = writeln!(
                    out,
                    "dialogue: tick {} started #{} {} owner {} listener {} kind {} source {}",
                    tick.0,
                    conversation.0,
                    dialogue,
                    object(owner),
                    entity(*listener),
                    kind_name(*kind),
                    start_source(source)
                );
            }
            CoreEvent::DialogueStartRefused {
                tick,
                dialogue,
                caller,
                reason,
            } => {
                let name = if dialogue.is_empty() { "-" } else { dialogue };
                let _ = writeln!(
                    out,
                    "dialogue: tick {} start refused {} by {} {}",
                    tick.0,
                    name,
                    object(caller),
                    refusal_name(*reason)
                );
            }
            CoreEvent::DialogueNodeEntered {
                tick,
                node,
                entry,
                speaker,
                listener,
                text,
                tokens,
                replies,
                ticks,
                timing,
                ..
            } => {
                let strref = text
                    .strref
                    .map_or_else(|| "-".to_owned(), |s| s.to_string());
                let embedded = if text.embedded { " embedded" } else { "" };
                let replies: Vec<String> = replies
                    .iter()
                    // A spent reply (ADR-0046) is marked, as the panel dims it.
                    .map(|r| {
                        let spent = if r.exhausted { "(spent)" } else { "" };
                        format!("{}:r{}{spent}", r.index, r.reply)
                    })
                    .collect();
                let tokens = if tokens.is_empty() {
                    String::new()
                } else {
                    let numbers: Vec<String> =
                        tokens.iter().map(|t| t.number.to_string()).collect();
                    format!(" tokens [{}]", numbers.join(","))
                };
                let _ = writeln!(
                    out,
                    "dialogue: tick {} node {} entry {} speaker {} listener {} strref {}{}{} replies [{}] {} ticks {}",
                    tick.0,
                    node.0,
                    entry,
                    entity(*speaker),
                    entity(*listener),
                    strref,
                    embedded,
                    tokens,
                    replies.join(" "),
                    ticks,
                    timing_name(*timing)
                );
            }
            CoreEvent::DialogueAwaitingReply { tick, node, .. } => {
                let _ = writeln!(
                    out,
                    "dialogue: tick {} awaiting reply to node {}",
                    tick.0, node.0
                );
            }
            CoreEvent::DialogueReplyChosen {
                tick,
                node,
                index,
                reply,
                automatic,
                ..
            } => {
                let auto = if *automatic { ", automatic" } else { "" };
                let _ = writeln!(
                    out,
                    "dialogue: tick {} reply chosen index {} (reply {}{}) at node {}",
                    tick.0, index, reply, auto, node.0
                );
            }
            CoreEvent::DialoguePauseChanged { tick, paused, .. } => {
                let _ = writeln!(
                    out,
                    "dialogue: tick {} {}",
                    tick.0,
                    if *paused { "paused" } else { "resumed" }
                );
            }
            CoreEvent::DialogueCamera { tick, shot, .. } => {
                let mut line = format!("dialogue: tick {} camera angle {}", tick.0, shot.angle);
                if let Some(id) = shot.camera_id {
                    let _ = write!(line, " camera id {id}");
                }
                if let Some(s) = shot.static_camera {
                    let _ = write!(line, " static camera #{}", s.index);
                }
                if let Some(a) = shot.animation {
                    let _ = write!(line, " animation {a}");
                }
                if let Some(m) = &shot.model {
                    let _ = write!(line, " model {m}");
                }
                if let Some(f) = shot.field_of_view_millideg {
                    let _ = write!(line, " fov {f}");
                }
                out.push_str(&line);
                out.push('\n');
            }
            CoreEvent::DialogueEnded {
                tick,
                conversation,
                reason,
            } => {
                let _ = writeln!(
                    out,
                    "dialogue: tick {} ended #{} {}",
                    tick.0,
                    conversation.0,
                    end_reason_name(*reason)
                );
            }
            CoreEvent::DialogueConditionFailed {
                tick,
                script,
                failure,
                ..
            } => {
                let _ = writeln!(
                    out,
                    "dialogue: tick {} condition failed {} {}",
                    tick.0,
                    script,
                    failure_name(*failure)
                );
            }
            CoreEvent::JournalUpdated {
                tick,
                quest,
                state,
                previous,
                source,
            } => {
                let was = previous.map_or_else(|| "absent".to_owned(), |p| p.to_string());
                let _ = writeln!(
                    out,
                    "dialogue: tick {} journal {} {} (was {}) {}",
                    tick.0,
                    quest,
                    state,
                    was,
                    journal_source_name(*source)
                );
            }
            CoreEvent::ScriptRan {
                tick,
                script,
                caller,
                source: ScriptSource::Dialogue(role),
                outcome,
                ..
            } => {
                let _ = writeln!(
                    out,
                    "dialogue: tick {} script {} role {} on {} {}",
                    tick.0,
                    script,
                    script_role_name(*role),
                    object(caller),
                    crate::module_scripts::outcome_label(outcome)
                );
            }
            _ => {}
        }
    }
    out
}

fn pairs(map: &BTreeMap<String, u64>) -> String {
    if map.is_empty() {
        return "none".into();
    }
    map.iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The dialogue counters of a run: one line.
#[must_use]
pub fn render_stats(stats: &DialogueStats) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "dialogue: started ({}); refused ({}); ended ({}); nodes {}; timing ({}); replies chosen {}, automatic {}, skips {}",
        pairs(&stats.started),
        pairs(&stats.refused),
        pairs(&stats.ended),
        stats.nodes,
        pairs(&stats.timing),
        stats.replies_chosen,
        stats.replies_automatic,
        stats.skips
    );
    let _ = writeln!(
        out,
        "dialogue scripts: conditions run {}, failed ({}); node scripts run {}; end scripts run {}; missing ({})",
        stats.conditions,
        pairs(&stats.conditions_failed),
        stats.node_scripts,
        stats.end_scripts,
        pairs(&stats.scripts_missing)
    );
    let _ = writeln!(
        out,
        "dialogue effects: quest updates {}, plot-XP nodes {} (paid {}, unknown {}); participants unresolved {}; pause without conversation {}; camera without conversation {}; wait-flag bits unread {}; unknown AnimList ids ({})",
        stats.quest_updates,
        stats.plot_xp_nodes,
        stats.plot_xp_paid,
        stats.plot_xp_unknown,
        stats.participants_unresolved,
        stats.pause_without_conversation,
        stats.camera_without_conversation,
        stats.wait_flags_unread,
        stats
            .node_animations_unknown
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(" ")
    );
    out
}

/// `name old->new` for every number and boolean global whose value differs
/// (a name missing on one side prints `-`), names in order.
#[must_use]
pub fn globals_changed(before: &Globals, after: &Globals) -> Vec<String> {
    let mut out = Vec::new();
    let names: std::collections::BTreeSet<&String> =
        before.numbers.keys().chain(after.numbers.keys()).collect();
    for name in names {
        let (a, b) = (before.numbers.get(name), after.numbers.get(name));
        if a != b {
            out.push(format!(
                "{name} {}->{}",
                a.map_or_else(|| "-".to_owned(), ToString::to_string),
                b.map_or_else(|| "-".to_owned(), ToString::to_string)
            ));
        }
    }
    let names: std::collections::BTreeSet<&String> = before
        .booleans
        .keys()
        .chain(after.booleans.keys())
        .collect();
    for name in names {
        let (a, b) = (before.booleans.get(name), after.booleans.get(name));
        if a != b {
            out.push(format!(
                "{name} {}->{}",
                a.map_or_else(|| "-".to_owned(), ToString::to_string),
                b.map_or_else(|| "-".to_owned(), ToString::to_string)
            ));
        }
    }
    out
}

/// The journal and changed-globals lines of a run.
#[must_use]
pub fn render_state_changes(journal: &BTreeMap<String, i32>, changed_globals: &[String]) -> String {
    let mut out = String::new();
    let list: Vec<String> = journal.iter().map(|(q, s)| format!("{q}={s}")).collect();
    let _ = writeln!(
        out,
        "journal ({}): {}",
        list.len(),
        if list.is_empty() {
            "none".to_owned()
        } else {
            list.join(" ")
        }
    );
    let _ = writeln!(
        out,
        "globals changed ({}): {}",
        changed_globals.len(),
        if changed_globals.is_empty() {
            "none".to_owned()
        } else {
            changed_globals.join(", ")
        }
    );
    out
}

fn names(list: &[String]) -> String {
    if list.is_empty() {
        "none".into()
    } else {
        list.join(", ")
    }
}

/// `content dialogue <module>`: the conversations a module's objects can
/// start, with counts per conversation, and the library totals. Resref names
/// and counts only.
#[must_use]
pub fn render_content(
    module: &str,
    report: &DialogueLoadReport,
    library: Option<&DialogueLibrary>,
) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "content dialogue: module {module}");
    let _ = writeln!(
        out,
        "named by objects ({}): {}",
        report.named_by_objects.len(),
        names(&report.named_by_objects)
    );
    let _ = writeln!(
        out,
        "named by scripts ({}): {}",
        report.named_by_scripts.len(),
        names(&report.named_by_scripts)
    );
    let Some(library) = library else {
        let _ = writeln!(out, "no dialogue library (scripts are off)");
        return out;
    };
    for (name, ld) in library.dialogues() {
        let origin = if report.named_by_objects.contains(name) {
            "object"
        } else if report.named_by_scripts.contains(name) {
            "script"
        } else {
            "closure"
        };
        let starting = ld.starting();
        let conditional = starting
            .iter()
            .filter(|l| {
                cotoroid_core::dialogue::library::LoadedDialogue::link_condition(l).is_some()
            })
            .count();
        let voiced = ld.audio.iter().flatten().count();
        let scripts = ld.scripts();
        let missing: Vec<String> = scripts
            .iter()
            .filter(|s| report.scripts_missing.contains(s))
            .cloned()
            .collect();
        let kind = if ld.dlg.header.conversation_type == Some(1) {
            "computer"
        } else {
            "cinematic"
        };
        let _ = writeln!(
            out,
            "conversation {name} ({origin}, {kind}): starting links {} ({conditional} conditional), entries {}, replies {}, voiced entries {}, scripts named {}, missing {}{}{}",
            starting.len(),
            ld.dlg.entries.len(),
            ld.dlg.replies.len(),
            voiced,
            scripts.len(),
            missing.len(),
            if missing.is_empty() {
                String::new()
            } else {
                format!(" ({})", missing.join(", "))
            },
            match (ld.unequips_held_items(), ld.unequips_head_gear()) {
                (false, false) => "",
                (true, false) => ", hides held items",
                (false, true) => ", hides head gear",
                (true, true) => ", hides held items and head gear",
            }
        );
        // Openings that play as a bark when chosen (ADR-0018 am. 20), named
        // by their conditions, where the dialogue's other openings do not.
        let barks: Vec<&cotoroid_formats::dlg::DlgLink> = starting
            .iter()
            .filter(|l| {
                l.index
                    .and_then(|i| usize::try_from(i).ok())
                    .is_some_and(|i| ld.is_bark_entry(i, None))
            })
            .collect();
        if !barks.is_empty() && barks.len() < starting.len() {
            let conditions: Vec<String> = barks
                .iter()
                .map(|l| {
                    cotoroid_core::dialogue::library::LoadedDialogue::link_condition(l)
                        .unwrap_or_else(|| "(none)".to_owned())
                })
                .collect();
            let _ = writeln!(
                out,
                "  bark openings {} of {}: conditions {}",
                barks.len(),
                starting.len(),
                conditions.join(", ")
            );
        }
    }
    let (mut held, mut head, mut both) = (0_usize, 0_usize, 0_usize);
    for ld in library.dialogues().values() {
        let (h, g) = (ld.unequips_held_items(), ld.unequips_head_gear());
        held += usize::from(h);
        head += usize::from(g);
        both += usize::from(h && g);
    }
    let _ = writeln!(
        out,
        "hiding options (UnequipItems, UnequipHItem): held items {held}, head gear {head}, both {both}, of {} loaded conversations",
        library.dialogues().len()
    );
    let _ = writeln!(
        out,
        "conversations missing ({}): {}",
        report.missing.len(),
        names(&report.missing)
    );
    let _ = writeln!(
        out,
        "conversations unreadable ({}): {}",
        report.unreadable.len(),
        names(&report.unreadable)
    );
    let _ = writeln!(out, "{}", render_totals(report));
    out
}

/// The one-line dialogue library summary (`module load`, `content dialogue`).
#[must_use]
pub fn render_totals(r: &DialogueLoadReport) -> String {
    format!(
        "dialogues: named by objects {}, by scripts {}; loaded {}, missing {}, unreadable {}{}; entries {} (voiced {}, voice missing {}); cameras {}; scripts named {}, loaded {}, missing {}, unreadable {}",
        r.named_by_objects.len(),
        r.named_by_scripts.len(),
        r.loaded,
        r.missing.len(),
        r.unreadable.len(),
        if r.truncated { " (truncated)" } else { "" },
        r.entries,
        r.entries_voiced,
        r.entries_voice_missing,
        r.cameras,
        r.scripts_named,
        r.scripts_loaded,
        r.scripts_missing.len(),
        r.scripts_unreadable.len()
    )
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use cotoroid_core::dialogue::library::LoadedDialogue;
    use cotoroid_formats::dlg::{Dlg, DlgLink, DlgNode};
    use cotoroid_formats::gff::{LocString, ResRef};
    use cotoroid_protocol::{
        CameraShot, ConversationId, DialogueEndReason, DialogueText, NodeTiming, ReplyView,
        ScriptObject, ScriptOutcome, Tick, TokenValue,
    };

    use super::*;

    fn player() -> EntityId {
        EntityId::new(0, 0)
    }

    #[test]
    fn skip_node_takes_a_tick_and_a_node() {
        let c = parse_skip_node("90:7", player()).expect("a word");
        assert_eq!(c.tick, 90);
        assert_eq!(
            c.command,
            CoreCommand::SkipNode {
                actor: player(),
                node: DialogueNodeId(7),
            }
        );
        assert!(parse_skip_node("90", player()).is_err());
        assert!(parse_skip_node("x:7", player()).is_err());
    }

    #[test]
    fn reply_words_parse_and_round_trip() {
        let c = parse_reply("120:7:2", player()).unwrap();
        assert_eq!(c.tick, 120);
        assert_eq!(
            c.command,
            CoreCommand::SelectReply {
                actor: player(),
                node: DialogueNodeId(7),
                reply: 2
            }
        );
        assert!(parse_reply("1:2", player()).is_err());
        assert!(parse_reply("1:2:3:4", player()).is_err());
        assert!(parse_reply("x:2:3", player()).is_err());
        assert!(parse_reply("1:-2:3", player()).is_err());
        assert!(parse_reply("1:2:-3", player()).is_err());
        let script = vec![
            parse_reply("120:7:2", player()).unwrap(),
            parse_reply(" 300 : 9 : 0 ", player()).unwrap(),
        ];
        assert_eq!(reply_words(&script), "--reply 120:7:2 --reply 300:9:0");
        assert_eq!(reply_words(&[]), "");
    }

    #[test]
    fn answers_list_the_words_and_prompts() {
        let generated = vec![parse_reply("5:3:1", player()).unwrap()];
        let prompts = vec![AnsweredPrompt {
            node: DialogueNodeId(3),
            offered: 2,
            chosen: 1,
            tick: 5,
        }];
        let text = render_answers(&generated, &prompts);
        assert_eq!(
            text,
            "reply words (1): --reply 5:3:1\nprompt 0: node 3 offered 2 chosen 1 at tick 5\n"
        );
    }

    fn sample_events() -> Vec<CoreEvent> {
        let conversation = ConversationId(1);
        let owner = ScriptObject::Entity(EntityId::new(2, 0));
        vec![
            CoreEvent::DialogueStarted {
                tick: Tick(8),
                conversation,
                dialogue: "syn_dlg".into(),
                owner,
                listener: Some(player()),
                kind: DialogueKind::Cinematic,
                source: DialogueStartSource::Action { caller: owner },
            },
            CoreEvent::DialogueNodeEntered {
                tick: Tick(8),
                conversation,
                node: DialogueNodeId(3),
                entry: 5,
                speaker: Some(EntityId::new(2, 0)),
                voice_resref: None,
                lip_resrefs: Vec::new(),
                listener: Some(player()),
                text: DialogueText {
                    strref: Some(1234),
                    embedded: false,
                },
                tokens: vec![TokenValue {
                    number: 9,
                    value: "SECRET VALUE".into(),
                }],
                replies: vec![
                    ReplyView {
                        index: 0,
                        reply: 4,
                        text: DialogueText::default(),
                        exhausted: false,
                    },
                    ReplyView {
                        index: 1,
                        reply: 7,
                        text: DialogueText::default(),
                        exhausted: true,
                    },
                ],
                ticks: 120,
                timing: NodeTiming::VoiceOver,
            },
            CoreEvent::DialogueAwaitingReply {
                tick: Tick(128),
                conversation,
                node: DialogueNodeId(3),
            },
            CoreEvent::DialogueReplyChosen {
                tick: Tick(129),
                conversation,
                node: DialogueNodeId(3),
                index: 1,
                reply: 7,
                automatic: false,
            },
            CoreEvent::DialoguePauseChanged {
                tick: Tick(130),
                conversation,
                paused: true,
            },
            CoreEvent::DialogueCamera {
                tick: Tick(131),
                conversation,
                shot: CameraShot {
                    angle: 4,
                    camera_id: Some(2),
                    static_camera: Some(EntityId::new(12, 0)),
                    animation: Some(1200),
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
                },
            },
            CoreEvent::DialogueConditionFailed {
                tick: Tick(132),
                conversation,
                script: "syn_cond".into(),
                failure: ConditionFailure::Aborted,
            },
            CoreEvent::JournalUpdated {
                tick: Tick(133),
                quest: "syn_quest".into(),
                state: 10,
                previous: Some(5),
                source: JournalSource::Dialogue,
            },
            CoreEvent::ScriptRan {
                tick: Tick(134),
                script: "syn_end".into(),
                caller: owner,
                source: ScriptSource::Dialogue(DialogueScript::End),
                outcome: ScriptOutcome::Completed,
                instructions: 5,
            },
            CoreEvent::DialogueEnded {
                tick: Tick(134),
                conversation,
                reason: DialogueEndReason::Finished,
            },
            CoreEvent::DialogueStartRefused {
                tick: Tick(200),
                dialogue: "syn_dlg".into(),
                caller: owner,
                reason: DialogueRefusal::Busy,
            },
        ]
    }

    #[test]
    fn trace_prints_ids_and_numbers_never_values() {
        let text = render_trace(&sample_events());
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines[0],
            "dialogue: tick 8 started #1 syn_dlg owner #2 listener #0 kind cinematic source action(#2)"
        );
        assert_eq!(
            lines[1],
            "dialogue: tick 8 node 3 entry 5 speaker #2 listener #0 strref 1234 tokens [9] replies [0:r4 1:r7(spent)] 120 ticks voice_over"
        );
        assert_eq!(lines[2], "dialogue: tick 128 awaiting reply to node 3");
        assert_eq!(
            lines[3],
            "dialogue: tick 129 reply chosen index 1 (reply 7) at node 3"
        );
        assert_eq!(lines[4], "dialogue: tick 130 paused");
        assert_eq!(
            lines[5],
            "dialogue: tick 131 camera angle 4 camera id 2 static camera #12 animation 1200"
        );
        assert_eq!(
            lines[6],
            "dialogue: tick 132 condition failed syn_cond aborted"
        );
        assert_eq!(
            lines[7],
            "dialogue: tick 133 journal syn_quest 10 (was 5) dialogue"
        );
        assert_eq!(
            lines[8],
            "dialogue: tick 134 script syn_end role end on #2 completed"
        );
        assert_eq!(lines[9], "dialogue: tick 134 ended #1 finished");
        assert_eq!(
            lines[10],
            "dialogue: tick 200 start refused syn_dlg by #2 busy"
        );
        assert_eq!(lines.len(), 11);
        assert!(!text.contains("SECRET VALUE"));
    }

    #[test]
    fn automatic_replies_and_begin_sources_are_marked() {
        let owner = ScriptObject::Entity(EntityId::new(2, 0));
        let events = vec![
            CoreEvent::DialogueStarted {
                tick: Tick(1),
                conversation: ConversationId(2),
                dialogue: "d".into(),
                owner,
                listener: None,
                kind: DialogueKind::Bark,
                source: DialogueStartSource::Begin {
                    caller: owner,
                    in_dialog_hook: true,
                },
            },
            CoreEvent::DialogueReplyChosen {
                tick: Tick(2),
                conversation: ConversationId(2),
                node: DialogueNodeId(1),
                index: 0,
                reply: 0,
                automatic: true,
            },
        ];
        let text = render_trace(&events);
        assert!(
            text.contains("listener - kind bark source begin_hook(#2)"),
            "{text}"
        );
        assert!(
            text.contains("reply chosen index 0 (reply 0, automatic)"),
            "{text}"
        );
    }

    #[test]
    fn stats_and_state_changes_render() {
        let mut stats = DialogueStats::default();
        stats.started.insert("action".into(), 1);
        stats.ended.insert("finished".into(), 1);
        stats.nodes = 3;
        stats.timing.insert("voice_over".into(), 2);
        stats.timing.insert("text".into(), 1);
        stats.replies_chosen = 1;
        stats.replies_automatic = 1;
        stats.conditions = 6;
        stats.conditions_failed.insert("aborted".into(), 1);
        stats.node_scripts = 2;
        stats.end_scripts = 1;
        stats.scripts_missing.insert("condition".into(), 1);
        stats.quest_updates = 1;
        stats.plot_xp_nodes = 2;
        let text = render_stats(&stats);
        assert!(text.contains("started (action=1); refused (none); ended (finished=1); nodes 3; timing (text=1 voice_over=2); replies chosen 1, automatic 1"), "{text}");
        assert!(text.contains("conditions run 6, failed (aborted=1); node scripts run 2; end scripts run 1; missing (condition=1)"), "{text}");
        assert!(
            text.contains("quest updates 1, plot-XP nodes 2 (paid 0, unknown 0)"),
            "{text}"
        );

        let mut before = Globals::default();
        before.numbers.insert("a".into(), 1);
        before.numbers.insert("same".into(), 3);
        before.booleans.insert("flag".into(), false);
        let mut after = before.clone();
        after.numbers.insert("a".into(), 4);
        after.numbers.insert("fresh".into(), 2);
        after.booleans.insert("flag".into(), true);
        let changed = globals_changed(&before, &after);
        assert_eq!(changed, vec!["a 1->4", "fresh -->2", "flag false->true"]);
        let journal: BTreeMap<String, i32> = [("q1".to_owned(), 10), ("q2".to_owned(), 20)].into();
        let text = render_state_changes(&journal, &changed);
        assert!(text.contains("journal (2): q1=10 q2=20"), "{text}");
        assert!(
            text.contains("globals changed (3): a 1->4, fresh -->2, flag false->true"),
            "{text}"
        );
        let empty = render_state_changes(&BTreeMap::new(), &[]);
        assert!(empty.contains("journal (0): none"), "{empty}");
        assert!(empty.contains("globals changed (0): none"), "{empty}");
    }

    fn link(index: u32, cond: Option<&str>) -> DlgLink {
        DlgLink {
            index: Some(index),
            active: cond.map(ResRef::new),
            ..DlgLink::default()
        }
    }

    #[test]
    fn content_listing_counts_links_entries_and_missing_scripts() {
        let entry = DlgNode {
            text: Some(LocString {
                strref: Some(1),
                substrings: Vec::new(),
            }),
            script: Some(ResRef::new("syn_node")),
            reply_links: Some(vec![link(0, Some("syn_cond"))]),
            ..DlgNode::default()
        };
        let mut dlg = Dlg {
            entries: vec![entry.clone(), entry],
            replies: vec![DlgNode::default()],
            starting: vec![link(0, Some("syn_cond")), link(1, None)],
            ..Dlg::default()
        };
        dlg.header.end_conversation = Some(ResRef::new("syn_end"));
        let ld = LoadedDialogue {
            name: "syn_dlg".into(),
            digest: String::new(),
            dlg,
            audio: vec![None, None],
            camera_animations: None,
            stunt_animations: BTreeMap::new(),
            stunt_digests: BTreeMap::new(),
            stunt_area_space: Default::default(),
            alien_voice_tables_missing: 0,
        };
        let library = DialogueLibrary::new([ld], BTreeMap::new());
        let report = DialogueLoadReport {
            named_by_objects: vec!["syn_dlg".into()],
            loaded: 1,
            missing: vec!["other_dlg".into()],
            scripts_named: 3,
            scripts_loaded: 2,
            scripts_missing: vec!["syn_end".into()],
            entries: 2,
            ..DialogueLoadReport::default()
        };
        let text = render_content("syn_module", &report, Some(&library));
        assert!(
            text.contains("content dialogue: module syn_module"),
            "{text}"
        );
        assert!(text.contains("named by objects (1): syn_dlg"), "{text}");
        assert!(text.contains("named by scripts (0): none"), "{text}");
        assert!(
            text.contains(
                "conversation syn_dlg (object, cinematic): starting links 2 (1 conditional), entries 2, replies 1, voiced entries 0, scripts named 3, missing 1 (syn_end)"
            ),
            "{text}"
        );
        assert!(
            text.contains(
                "hiding options (UnequipItems, UnequipHItem): held items 0, head gear 0, both 0, of 1 loaded conversations"
            ),
            "{text}"
        );
        assert!(
            text.contains("conversations missing (1): other_dlg"),
            "{text}"
        );
        assert!(text.contains("dialogues: named by objects 1, by scripts 0; loaded 1, missing 1, unreadable 0; entries 2"), "{text}");
        let off = render_content("m", &report, None);
        assert!(off.contains("no dialogue library"), "{off}");
    }

    #[test]
    fn content_listing_names_the_hiding_options_and_counts_them() {
        let make = |name: &str, items: Option<u8>, head: Option<u8>| {
            let mut dlg = Dlg::default();
            dlg.header.unequip_items = items;
            dlg.header.unequip_h_item = head;
            LoadedDialogue {
                name: name.into(),
                digest: String::new(),
                dlg,
                audio: Vec::new(),
                camera_animations: None,
                stunt_animations: BTreeMap::new(),
                stunt_digests: BTreeMap::new(),
                stunt_area_space: Default::default(),
                alien_voice_tables_missing: 0,
            }
        };
        let library = DialogueLibrary::new(
            [
                make("syn_a", None, None),
                make("syn_b", Some(1), Some(0)),
                make("syn_c", Some(0), Some(1)),
                make("syn_d", Some(1), Some(1)),
            ],
            BTreeMap::new(),
        );
        let report = DialogueLoadReport {
            named_by_objects: vec![
                "syn_a".into(),
                "syn_b".into(),
                "syn_c".into(),
                "syn_d".into(),
            ],
            loaded: 4,
            ..DialogueLoadReport::default()
        };
        let text = render_content("syn_module", &report, Some(&library));
        let line = |name: &str| {
            text.lines()
                .find(|l| l.starts_with(&format!("conversation {name} ")))
                .unwrap_or_default()
                .to_owned()
        };
        assert!(!line("syn_a").contains("hides"), "{text}");
        assert!(line("syn_b").ends_with(", hides held items"), "{text}");
        assert!(line("syn_c").ends_with(", hides head gear"), "{text}");
        assert!(
            line("syn_d").ends_with(", hides held items and head gear"),
            "{text}"
        );
        assert!(
            text.contains(
                "hiding options (UnequipItems, UnequipHItem): held items 2, head gear 2, both 1, of 4 loaded conversations"
            ),
            "{text}"
        );
    }
}
