// SPDX-License-Identifier: GPL-3.0-or-later

//! The voiced lines that may be spoken next, for a frontend that prepares them (ADR-0071 amendment 1).
//!
//! Which line comes is decided by conditions, and a condition is a script that may do anything, so none is run here:
//! all lines that could follow are named. Nothing in the world changes.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use cotoroid_formats::dlg::DlgLink;
use cotoroid_protocol::{DialogueText, EntityId, ScriptObject};

use super::library::{LoadedDialogue, voice_name};
use crate::world::World;

/// A voiced line that may be spoken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineAhead {
    /// The voice's resref (lowercase).
    pub voice: String,
    /// What it says.
    pub text: DialogueText,
    /// Who would say it now.
    pub speaker: EntityId,
}

fn targets(links: &[DlgLink]) -> impl Iterator<Item = usize> + '_ {
    links
        .iter()
        .filter_map(|link| usize::try_from(link.index?).ok())
}

impl World {
    /// The voiced lines that may follow the one of the running conversation, nearest first. A line without a voice is
    /// passed over for those after it. Empty without a conversation.
    #[must_use]
    pub fn lines_after_this(&self) -> Vec<LineAhead> {
        let Some(now) = self.dialogue().and_then(|state| state.active.as_ref()) else {
            return Vec::new();
        };
        let Some(own) = self.loaded(&now.dialogue) else {
            return Vec::new();
        };
        // The conditions of these replies have been answered already.
        let replies = now
            .offered
            .iter()
            .filter_map(|reply| usize::try_from(*reply).ok());
        let next = replies
            .flat_map(|reply| targets(own.reply_links(reply)))
            .collect();
        self.voiced_from(&own, now.owner, next)
    }

    /// The voiced lines with which the conversations of the people here may begin, those of the nearest to the player
    /// first. Of several who share a conversation only the nearest counts.
    #[must_use]
    pub fn opening_lines(&self) -> Vec<LineAhead> {
        let Some(from) = self
            .player()
            .and_then(|player| self.entities.get(&player))
            .map(|player| player.position)
        else {
            return Vec::new();
        };
        let mut nearest: BTreeMap<String, (i128, EntityId)> = BTreeMap::new();
        for (id, entity) in &self.entities {
            let Some(name) = self.own_conversation(ScriptObject::Entity(*id)) else {
                continue;
            };
            let far = |a: i64, b: i64| (i128::from(a) - i128::from(b)).pow(2);
            let to = entity.position;
            let distance = far(to.x_mm, from.x_mm) + far(to.y_mm, from.y_mm);
            let own = (distance, *id);
            nearest
                .entry(name.to_ascii_lowercase())
                .and_modify(|known| *known = own.min(*known))
                .or_insert(own);
        }
        let mut order: Vec<_> = nearest.into_iter().map(|(name, at)| (at, name)).collect();
        order.sort_unstable();
        order
            .into_iter()
            .filter_map(|((_, owner), name)| {
                let own = self.loaded(&name)?;
                let first = targets(own.starting()).collect();
                Some(self.voiced_from(&own, ScriptObject::Entity(owner), first))
            })
            .flatten()
            .collect()
    }

    /// The first voiced lines on every way from these entries.
    fn voiced_from(
        &self,
        own: &LoadedDialogue,
        owner: ScriptObject,
        mut next: VecDeque<usize>,
    ) -> Vec<LineAhead> {
        let (mut seen, mut found) = (BTreeSet::new(), Vec::new());
        while let Some(entry) = next.pop_front() {
            let Some(node) = own.entry(entry).filter(|_| seen.insert(entry)) else {
                continue;
            };
            let Some(speaker) = self.resolve_speaker(owner, node.speaker.as_deref()) else {
                continue;
            };
            if let Some(voice) = voice_name(node) {
                let text = own.entry_text(entry).unwrap_or_default();
                found.push(LineAhead {
                    voice,
                    text,
                    speaker,
                });
            } else {
                let replies = targets(own.entry_links(entry));
                next.extend(replies.flat_map(|reply| targets(own.reply_links(reply))));
            }
        }
        found
    }
}
