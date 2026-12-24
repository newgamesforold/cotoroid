// SPDX-License-Identifier: GPL-3.0-or-later

//! `ledger.json`: every distinct thing a run did, once, with the tick of the
//! first time and how often.
//!
//! A checklist of what a game offers is held against it after the run: which
//! quests moved, who was talked to, what was opened, who died, which zones were
//! entered and where the experience came from. The words are those of the plot
//! graph (`obj:<module>/<kind>#<index>`) and of a goal plan's checks
//! (`journal:<tag>=<state>`, `said:<dlg>:<entry>`), so a list made from either
//! matches without a table between them.
//!
//! Like `why.txt` it only reads: it changes neither the run nor its
//! checkpoints, and it is not part of what a replay verifies.

use std::collections::BTreeMap;

use cotoroid_protocol::{CoreEvent, EntityDescriptor, EntityId, EntityKind, ScriptObject};
use serde::{Deserialize, Serialize};

/// When a thing was first done, and how often (for `xp:` words, how many
/// points).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// The tick of the first time.
    pub first: u64,
    /// How often, or how many points.
    pub count: i64,
}

/// The tally of a run.
#[derive(Debug, Clone, Default)]
pub struct Ledger {
    module: String,
    /// The word of each object of the module.
    names: BTreeMap<EntityId, String>,
    talk: Option<String>,
    facts: BTreeMap<String, Entry>,
}

impl Ledger {
    /// A module is entered.
    pub fn enter(&mut self, tick: u64, module: &str, entities: &[EntityDescriptor]) {
        self.module = module.to_ascii_lowercase();
        self.names.clear();
        self.add(tick, format!("module:{}", self.module), 1);
        for e in entities {
            self.name(e);
        }
    }

    /// Learns an object's word: its place in the module's list, or the tag of
    /// one a script made.
    pub fn name(&mut self, e: &EntityDescriptor) {
        let kind = match e.kind {
            EntityKind::Creature => "creature",
            EntityKind::Door => "door",
            EntityKind::Placeable => "placeable",
            EntityKind::Trigger => "trigger",
            EntityKind::Encounter => "encounter",
            _ => return,
        };
        let word = if let Some(i) = e.git_index {
            format!("{}/{kind}#{i}", self.module)
        } else {
            let tag = [&e.tag, &e.template]
                .into_iter()
                .flatten()
                .find(|t| !t.is_empty());
            let Some(tag) = tag else { return };
            format!("{}/{kind}:{}", self.module, tag.to_ascii_lowercase())
        };
        self.names.insert(e.id, word);
    }

    /// The events of one step. `player` is the main character, whose
    /// experience is counted.
    pub fn note_step(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
        party: &[EntityId],
        player: Option<EntityId>,
    ) {
        // Experience that comes in the tick a creature dies is for the kill.
        let kill = events.iter().any(|e| matches!(e, CoreEvent::Died { .. }));
        for event in events {
            match event {
                CoreEvent::ObjectCreated { descriptor, .. }
                | CoreEvent::NpcSpawned { descriptor, .. } => self.name(descriptor),
                CoreEvent::JournalUpdated { quest, state, .. } => {
                    self.add(
                        tick,
                        format!("journal:{}={state}", quest.to_ascii_lowercase()),
                        1,
                    );
                }
                CoreEvent::DialogueStarted {
                    dialogue, owner, ..
                } => {
                    self.talk = Some(dialogue.to_ascii_lowercase());
                    if let ScriptObject::Entity(id) = owner {
                        self.add_object(tick, "talk", *id);
                    }
                }
                CoreEvent::DialogueNodeEntered { entry, .. } => {
                    if let Some(talk) = &self.talk {
                        let word = format!("said:{talk}:{entry}");
                        self.add(tick, word, 1);
                    }
                }
                CoreEvent::ContainerOpened {
                    container,
                    reopened: false,
                    ..
                } => self.add_object(tick, "opened", *container),
                CoreEvent::TriggerEntered {
                    trigger, entity, ..
                } if party.contains(entity) => self.add_object(tick, "entered", *trigger),
                CoreEvent::Died { entity, .. } => self.add_object(tick, "died", *entity),
                CoreEvent::StoreOpened { .. } => {
                    self.add(tick, format!("store:{}", self.module), 1);
                }
                CoreEvent::InfluenceChanged { npc, change, .. } => {
                    let way = if *change > 0 { "gained" } else { "lost" };
                    self.add(
                        tick,
                        format!("influence:{npc}:{way}"),
                        i64::from(change.abs()),
                    );
                }
                CoreEvent::ExperienceChanged {
                    creature, change, ..
                } if Some(*creature) == player && *change > 0 => {
                    let from = if kill { "kills" } else { "other" };
                    self.add(
                        tick,
                        format!("xp:{}:{from}", self.module),
                        i64::from(*change),
                    );
                }
                _ => {}
            }
        }
    }

    fn add_object(&mut self, tick: u64, did: &str, id: EntityId) {
        if let Some(name) = self.names.get(&id) {
            let word = format!("{did}:{name}");
            self.add(tick, word, 1);
        }
    }

    fn add(&mut self, tick: u64, word: String, n: i64) {
        self.facts
            .entry(word)
            .or_insert(Entry {
                first: tick,
                count: 0,
            })
            .count += n;
    }

    /// Everything done, by word.
    #[must_use]
    pub fn facts(&self) -> &BTreeMap<String, Entry> {
        &self.facts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_protocol::{JournalSource, Tick};

    fn object(index: u32, kind: EntityKind, git: Option<u32>, tag: &str) -> EntityDescriptor {
        serde_json::from_value(serde_json::json!({
            "id": EntityId::new(index, 0),
            "kind": kind,
            "tag": tag,
            "template": null,
            "model": null,
            "git_index": git,
        }))
        .expect("a descriptor")
    }

    fn count(l: &Ledger, word: &str) -> Option<(u64, i64)> {
        l.facts().get(word).map(|e| (e.first, e.count))
    }

    /// Placed objects go by their place in the module, made ones by tag, and
    /// the first time and the number of times are kept.
    #[test]
    fn objects_are_named_as_the_plot_graph_names_them() {
        let mut l = Ledger::default();
        let (chest, made) = (EntityId::new(5, 0), EntityId::new(9, 0));
        l.enter(
            3,
            "SYN_m01",
            &[object(5, EntityKind::Placeable, Some(2), "syn_chest")],
        );
        l.name(&object(9, EntityKind::Creature, None, "Syn_Thug"));
        let opened = |reopened| CoreEvent::ContainerOpened {
            tick: Tick(10),
            container: chest,
            actor: EntityId::new(1, 0),
            reopened,
            items: Vec::new(),
        };
        l.note_step(10, &[opened(false)], &[], None);
        l.note_step(11, &[opened(true)], &[], None);
        l.note_step(
            12,
            &[CoreEvent::Died {
                tick: Tick(12),
                entity: made,
                killer: None,
                cause: cotoroid_protocol::DeathCause::Damage,
            }],
            &[],
            None,
        );
        assert_eq!(count(&l, "module:syn_m01"), Some((3, 1)));
        assert_eq!(count(&l, "opened:syn_m01/placeable#2"), Some((10, 1)));
        assert_eq!(count(&l, "died:syn_m01/creature:syn_thug"), Some((12, 1)));
    }

    /// Experience counts for the kill when something died in the tick, and
    /// only the main character's counts.
    #[test]
    fn experience_is_told_apart_by_kills() {
        let mut l = Ledger::default();
        let (player, mate) = (EntityId::new(1, 0), EntityId::new(2, 0));
        l.enter(0, "syn_m01", &[]);
        let earn = |who, change| CoreEvent::ExperienceChanged {
            tick: Tick(5),
            creature: who,
            experience: 1_000,
            change,
            level_pending: false,
        };
        let death = CoreEvent::Died {
            tick: Tick(5),
            entity: EntityId::new(7, 0),
            killer: Some(player),
            cause: cotoroid_protocol::DeathCause::Damage,
        };
        l.note_step(
            5,
            &[death, earn(player, 40), earn(mate, 32)],
            &[],
            Some(player),
        );
        l.note_step(6, &[earn(player, 100)], &[], Some(player));
        assert_eq!(count(&l, "xp:syn_m01:kills"), Some((5, 40)));
        assert_eq!(count(&l, "xp:syn_m01:other"), Some((6, 100)));
    }

    /// Quests, lines and zones use the words of a goal plan; a zone counts
    /// only when the party enters it.
    #[test]
    fn quests_lines_and_zones() {
        let mut l = Ledger::default();
        let (player, stranger) = (EntityId::new(1, 0), EntityId::new(8, 0));
        l.enter(
            0,
            "syn_m01",
            &[object(4, EntityKind::Trigger, Some(0), "syn_zone")],
        );
        let enter = |who| CoreEvent::TriggerEntered {
            tick: Tick(1),
            trigger: EntityId::new(4, 0),
            entity: who,
        };
        l.note_step(1, &[enter(stranger)], &[player], Some(player));
        assert_eq!(count(&l, "entered:syn_m01/trigger#0"), None);
        l.note_step(2, &[enter(player)], &[player], Some(player));
        assert_eq!(count(&l, "entered:syn_m01/trigger#0"), Some((2, 1)));
        l.note_step(
            3,
            &[CoreEvent::JournalUpdated {
                tick: Tick(3),
                quest: "Syn_Quest".to_string(),
                state: 20,
                previous: None,
                source: JournalSource::Script,
            }],
            &[player],
            Some(player),
        );
        assert_eq!(count(&l, "journal:syn_quest=20"), Some((3, 1)));
    }
}
