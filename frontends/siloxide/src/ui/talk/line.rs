// SPDX-License-Identifier: GPL-3.0-or-later
//! What is said now, as the panel of a conversation and the screen of a computer show it.

use cotoroid_frontend::camera::{ContentShot, panel_wanted, resolve_shot};
use cotoroid_frontend::stepper::{
    CONTINUE_REPLY, Stepper, reply_display_text, spoken_line, subtitle_first_page,
    terminal_skill_of,
};
use cotoroid_protocol::{CameraOwner, DialogueKind, EntityKind, ScriptObject};
use siloxide::prelude::*;

use crate::keys;
use crate::play::Play;
use crate::ui::theme::COLORS;

/// What some lines name instead of a key.
const KEY_MARK: &str = "<abutton>";
/// The things that help with a computer, and with a droid that is broken.
const SPIKE: &str = "k_computer_spike";
const PART: &str = "k_repair_part";

/// A check that a line or an answer is about, such as `[Persuade]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub name: String,
    pub color: Color,
    /// How well whoever answers knows it.
    pub value: Option<i32>,
}

impl Tag {
    /// The check with what one has for it.
    pub fn text(&self) -> String {
        self.value.map_or_else(
            || self.name.clone(),
            |value| format!("{} {value}", self.name),
        )
    }
}

/// One of the answers.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Reply {
    pub tag: Option<Tag>,
    pub text: String,
    /// It was given before, and nothing new comes of it.
    pub is_spent: bool,
    /// It has no words of its own.
    pub is_wordless: bool,
}

/// A line and its answers.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Line {
    pub is_terminal: bool,
    /// Bars above and below the picture leave less room.
    pub is_cinematic: bool,
    /// The picture is what a camera in the area sees, and has to stay free.
    pub is_feed: bool,
    pub speaker: String,
    pub tag: Option<Tag>,
    pub text: String,
    /// All its pages, if it has more than the one that is shown.
    pub whole: String,
    pub replies: Vec<Reply>,
    /// It or one of its answers says something. Silent shots do not, and have no panel.
    pub has_words: bool,
    pub awaits_reply: bool,
    pub can_skip: bool,
    pub node: u64,
    /// The conversation, by the core's count.
    pub conversation: u64,
    /// What helps with this computer, and how well the leader knows it.
    pub means: String,
}

/// What a check can be about, in small letters, and where the leader's own number for it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Own {
    Skill(&'static str),
    /// Its place among the six.
    Ability(usize),
    Nothing,
}

const CHECKS: [(&str, Own); 31] = [
    ("persuade", Own::Skill("persuade")),
    ("lie", Own::Skill("persuade")),
    ("bribe", Own::Skill("persuade")),
    ("threat", Own::Skill("persuade")),
    ("intimidate", Own::Skill("persuade")),
    ("computer", Own::Skill("computeruse")),
    ("computers", Own::Skill("computeruse")),
    ("computer skill", Own::Skill("computeruse")),
    ("computer use", Own::Skill("computeruse")),
    ("repair", Own::Skill("repair")),
    ("repair droid", Own::Skill("repair")),
    ("droid skill", Own::Skill("repair")),
    ("awareness", Own::Skill("awareness")),
    ("demolitions", Own::Skill("demolitions")),
    ("security", Own::Skill("security")),
    ("stealth", Own::Skill("stealth")),
    ("treat injury", Own::Skill("treatinjury")),
    ("strength", Own::Ability(0)),
    ("dexterity", Own::Ability(1)),
    ("constitution", Own::Ability(2)),
    ("intelligence", Own::Ability(3)),
    ("wisdom", Own::Ability(4)),
    ("charisma", Own::Ability(5)),
    ("force persuade", Own::Nothing),
    ("force persuasion", Own::Nothing),
    ("dominate mind", Own::Nothing),
    ("battle meditation", Own::Nothing),
    ("beast control", Own::Nothing),
    ("insight", Own::Nothing),
    ("willpower", Own::Nothing),
    ("sonic sensor", Own::Nothing),
];

/// What the words in brackets name, if all of them are checks.
fn check(name: &str) -> Option<Own> {
    let name = name.to_lowercase();
    let parts = name.split(['/', ',', '+']).map(|part| {
        let found = CHECKS.iter().find(|(own, _)| *own == part.trim());
        found.map(|(_, own)| *own)
    });
    let parts: Option<Vec<Own>> = parts.collect();
    parts?.first().copied()
}

/// Whether the words in brackets tell how a check went.
fn outcome(name: &str) -> Option<bool> {
    let name = name.to_lowercase();
    let last = name.rsplit(':').next().unwrap_or_default();
    match last.trim().trim_end_matches(['.', '!']) {
        "success" => Some(true),
        "failure" => Some(false),
        _ => None,
    }
}

/// The tag that a text begins with, if it is one of those that are known, and the rest.
fn split_tag(text: &str) -> (Option<Tag>, &str) {
    let inner = text.trim_start().strip_prefix('[');
    let Some((name, rest)) = inner.and_then(|inner| inner.split_once(']')) else {
        return (None, text);
    };
    let color = match (outcome(name), check(name)) {
        (Some(true), _) => COLORS.better,
        (Some(false), _) => COLORS.worse,
        (None, Some(_)) => COLORS.label,
        (None, None) => return (None, text),
    };
    let tag = Tag {
        name: name.trim_end_matches(['.', '!']).to_owned(),
        color,
        value: None,
    };
    (Some(tag), rest.trim())
}

/// What is within the brackets, if that is all of a text: what somebody does, or what the game explains.
#[must_use]
pub fn note(text: &str) -> Option<&str> {
    let inner = text.trim().strip_prefix('[')?.strip_suffix(']')?;
    (!inner.contains(['[', ']'])).then_some(inner)
}

/// What is said, and what the game explains in brackets after it. A few words in brackets, such as what someone does meanwhile, stay
/// with what is said.
#[must_use]
pub fn explained(text: &str) -> (&str, Option<&str>) {
    const LEAST: usize = 30;
    let text = text.trim_end();
    let end = text.strip_suffix(']');
    let parts = end.and_then(|inner| inner.rsplit_once('['));
    match parts {
        Some((said, told)) if told.len() >= LEAST && !told.contains(']') => {
            (said.trim_end(), Some(told))
        }
        _ => (text, None),
    }
}

/// What stands in brackets is not said, and has another colour.
fn told_apart(text: &str, runs: &mut Vec<Run>) {
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('[') {
        let Some((within, after)) = after.split_once(']') else {
            break;
        };
        runs.push(Run::new(before));
        runs.push(Run::new(&format!("[{within}]")).color(COLORS.label));
        rest = after;
    }
    runs.push(Run::new(rest));
}

/// The text in pieces, with the key to press where a line names one. For an answer, that is the key of its place.
pub fn pieces(text: &str, answer: Option<usize>) -> Vec<Run> {
    // Only letters of ASCII are made small, so that the places stay the same.
    let small = text.to_ascii_lowercase();
    let action = answer.map_or_else(|| "dialogue_continue".to_owned(), keys::reply);
    let (mut runs, mut done) = (Vec::new(), 0);
    for (at, mark) in small.match_indices(KEY_MARK) {
        told_apart(&text[done..at], &mut runs);
        runs.push(Run::prompt(action.as_str()));
        done = at + mark.len();
    }
    told_apart(&text[done..], &mut runs);
    runs.retain(|run| run.prompt.is_some() || !run.text.is_empty());
    runs
}

/// Whether the picture comes from a camera of the area.
fn is_feed(stepper: &Stepper) -> bool {
    let Some(shot) = stepper.camera_shot() else {
        return false;
    };
    let cameras = stepper
        .module_view()
        .map_or(&[][..], |module| &module.cameras[..]);
    stepper.control().camera == CameraOwner::Content
        && matches!(
            resolve_shot(&shot.shot, cameras),
            ContentShot::Static(_) | ContentShot::Animated { .. }
        )
}

/// How well the leader knows a skill, by the name that the game's tables have for it.
fn leaders(stepper: &Stepper, skill: &str) -> Option<i32> {
    let sheet = stepper.character_sheet(stepper.leader_id()?)?;
    let is_it = |label: &str| label.to_lowercase().replace(['_', ' '], "") == skill;
    let mut skills = sheet.skills.into_iter();
    let found = skills.find(|own| is_it(&own.skill.label));
    found.map(|own| own.value)
}

/// The leader's own number for a check that a line names.
fn value(stepper: &Stepper, name: &str) -> Option<i32> {
    match check(name)? {
        Own::Skill(skill) => leaders(stepper, skill),
        Own::Ability(place) => {
            let sheet = stepper.character_sheet(stepper.leader_id()?)?;
            sheet.abilities.get(place).map(|own| own.effective)
        }
        Own::Nothing => None,
    }
}

/// How many things help with it, and the leader's skill.
fn means(stepper: &Stepper, owner: ScriptObject) -> String {
    let kind = match owner {
        ScriptObject::Entity(id) => stepper.index_of(id).and_then(|at| stepper.entity_kind(at)),
        _ => None::<EntityKind>,
    };
    let is_repair = terminal_skill_of(kind) == "repair";
    let (tag, things, skill, word) = if is_repair {
        (PART, "Parts", "repair", "Repair")
    } else {
        (SPIKE, "Spikes", "computeruse", "Computer use")
    };
    let count: u32 = stepper
        .party_pack()
        .iter()
        .filter(|(_, item)| item.tag.eq_ignore_ascii_case(tag))
        .map(|(_, item)| item.stack.max(1))
        .sum();
    let value = leaders(stepper, skill);
    let mut words = format!("{things} {count}");
    if let Some(value) = value {
        words += &format!(" \u{b7} {word} {value}");
    }
    words
}

/// What is said now, if it is a conversation that takes the screen.
pub fn line(play: &Play) -> Option<Line> {
    let stepper = &play.stepper;
    let view = stepper.dialogue()?;
    let is_terminal = view.kind == DialogueKind::Computer;
    let texts = stepper.dialogue_text();
    let entry = texts.as_ref().and_then(|texts| texts.entry.clone());
    let has_ref: Vec<bool> = view
        .replies
        .iter()
        .map(|reply| !reply.text.is_empty())
        .collect();
    let answers = texts.as_ref().map(|texts| &texts.replies[..]);
    let has_words = panel_wanted(entry.as_deref(), &has_ref, answers);
    let mut answers = texts
        .map(|texts| texts.replies)
        .unwrap_or_default()
        .into_iter();
    let replies = view.replies.iter().map(|reply| {
        let resolved = answers.next().flatten();
        let text = if reply.text.is_empty() {
            CONTINUE_REPLY.to_owned()
        } else {
            reply_display_text(resolved, reply.text.strref)
        };
        // A computer shows its answers as they are.
        let (mut tag, words) = if is_terminal {
            (None, text.as_str())
        } else {
            split_tag(&text)
        };
        if let Some(tag) = &mut tag {
            tag.value = value(stepper, &tag.name);
        }
        Reply {
            tag,
            text: words.to_owned(),
            is_spent: reply.exhausted,
            is_wordless: text == CONTINUE_REPLY,
        }
    });
    let replies = replies.collect();
    let speaker = view
        .speaker
        .and_then(|id| stepper.character_sheet(id))
        .and_then(|sheet| sheet.name);
    let whole = spoken_line(entry);
    let mut said = subtitle_first_page(&whole);
    if said.trim().is_empty() {
        // Some silent shots have a blank text instead of none.
        said.clear();
    }
    let (tag, text) = if is_terminal {
        (None, said.as_str())
    } else {
        split_tag(&said)
    };
    Some(Line {
        is_terminal,
        is_cinematic: view.kind == DialogueKind::Cinematic,
        is_feed: is_terminal && is_feed(stepper),
        speaker: speaker.unwrap_or_default(),
        tag,
        text: text.to_owned(),
        whole,
        replies,
        has_words,
        awaits_reply: stepper.dialogue_awaiting_reply(),
        can_skip: stepper.dialogue_can_skip(),
        node: view.node.0,
        conversation: view.conversation.0,
        means: if is_terminal {
            means(stepper, view.owner)
        } else {
            String::new()
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_checks_become_tags() {
        let (tag, rest) = split_tag("[Persuade] Let me pass.");
        assert_eq!(tag.map(|tag| tag.name).as_deref(), Some("Persuade"));
        assert_eq!(rest, "Let me pass.");
        for name in [
            "Awareness",
            "Persuade/Lie",
            "Computer + Sonic Sensor",
            "Influence: Success",
        ] {
            let text = format!("[{name}] Hm.");
            assert_eq!(
                split_tag(&text).0.map(|tag| tag.name).as_deref(),
                Some(name)
            );
        }
        let (tag, rest) = split_tag("[Failure.] No.");
        assert_eq!(
            tag.map(|tag| (tag.name, tag.color)),
            Some(("Failure".to_owned(), COLORS.worse))
        );
        assert_eq!(rest, "No.");
        assert_eq!(split_tag("[Walk away]"), (None, "[Walk away]"));
        assert_eq!(split_tag("No brackets"), (None, "No brackets"));
    }

    #[test]
    fn what_is_in_brackets_is_told_apart_from_speech() {
        assert_eq!(note("[Press a key.]"), Some("Press a key."));
        assert_eq!(note("[She nods.] Yes."), None);
        assert_eq!(note("[One] and [two]"), None);
        let help = "Press a key to open the door in front of you.";
        let text = format!("Hurry! [{help}]");
        assert_eq!(explained(&text), ("Hurry!", Some(help)));
        assert_eq!(explained("Yes. [She nods.]"), ("Yes. [She nods.]", None));
        let runs = pieces("Well [she nods] yes", None);
        let colored: Vec<_> = runs.iter().map(|run| run.color.is_some()).collect();
        assert_eq!(colored, [false, true, false]);
        assert_eq!(
            pieces("An open [ bracket", None)
                .iter()
                .map(|run| &*run.text)
                .collect::<String>(),
            "An open [ bracket"
        );
    }

    #[test]
    fn a_key_is_shown_where_the_line_names_one() {
        let runs = pieces("Press <AButton> now", None);
        assert_eq!(runs.len(), 3);
        assert_eq!(runs[0].text, "Press ");
        assert!(runs[1].prompt.is_some());
        assert_eq!(runs[2].text, " now");
        assert_eq!(pieces("Just this", Some(1)).len(), 1);
    }
}
