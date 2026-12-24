// SPDX-License-Identifier: GPL-3.0-or-later

//! The recent action-queue events a save carries as `actions.recent`
//! (ADR-0059 amendment 1).
//!
//! A save holds every queue as it stands; this keeps how the queues got
//! there: which script queued an action, when it reached the front, and what
//! took it away (it finished, a `ClearAllActions` in a named script, an
//! engine clear, a steer, or it went some other way). Only script-queued
//! actions are watched, and not the ambient ones (`ActionRandomWalk`,
//! `ActionPlayAnimation`), so a fight's churn does not push a cutscene's
//! steps out of the list. Ids, kinds, tags and script resrefs only, never
//! text (ADR-0059 decision 4).
//!
//! Like the rest of [`crate::debug`], nothing here changes an outcome: no
//! rule reads it, and it is outside the snapshot and every hash.

use std::collections::{BTreeMap, VecDeque};

use cotoroid_protocol::{ActionId, ScriptObject};
use serde::{Deserialize, Serialize};

use crate::script::{Action, QueuedAction};
use crate::world::World;

/// How many events are kept.
pub const ACTIONS_CAPACITY: usize = 64;
/// How many actions are watched at once; past it the oldest are forgotten.
pub const WATCHED_CAPACITY: usize = 256;

/// What happened to a watched action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActionNote {
    /// A script queued it (`by`: the script's resref, empty when none ran).
    Queued {
        /// The script that queued it.
        by: String,
    },
    /// A script's action routine refused it (`not_commandable` or
    /// `queue_full`); it was never queued, so it has no id.
    Refused {
        /// Why.
        reason: String,
        /// The script that asked.
        by: String,
    },
    /// It reached the front and the action phase stepped it.
    Started,
    /// It finished (left the front of its queue by itself).
    Done,
    /// A clear removed it. `how` is `script` (`ClearAllActions`), `engine`
    /// (a clear of the core's own) or `steer` (a player's move or order);
    /// `by` is the script running at the time, empty when none ran.
    Cleared {
        /// Which clear.
        how: String,
        /// The script running.
        by: String,
    },
    /// It left its queue some other way, or its owner is gone.
    Gone,
}

/// One event of an action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionRecord {
    /// The tick.
    pub tick: u64,
    /// The queue's owner.
    pub owner: ScriptObject,
    /// The owner's tag (empty for the module and the area).
    pub tag: String,
    /// The action's id (0 for a refusal).
    pub action: u64,
    /// The action's kind ([`Action::kind_name`]; `resume_conversation` for
    /// `ActionResumeConversation`).
    pub kind: String,
    /// What happened.
    pub note: ActionNote,
}

/// One action queue as it stands (`World::action_queues`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueView {
    /// The queue's owner.
    pub owner: ScriptObject,
    /// The owner's tag (empty for the module and the area).
    pub tag: String,
    /// The queued actions, front first.
    pub actions: Vec<QueuedView>,
}

/// One queued action of a [`QueueView`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedView {
    /// The action's id.
    pub id: u64,
    /// Its kind, as [`ActionRecord::kind`].
    pub kind: String,
    /// Whether it reached the front and was stepped.
    pub started: bool,
}

#[derive(Debug, Clone)]
struct Watched {
    owner: ScriptObject,
    kind: &'static str,
    started: bool,
}

/// The recent events and the actions being watched.
#[derive(Debug, Clone, Default)]
pub(crate) struct ActionWatch {
    pub(crate) recent: VecDeque<ActionRecord>,
    watched: BTreeMap<ActionId, Watched>,
}

/// The name an action is recorded under, `None` for the ambient kinds that
/// are not watched.
#[must_use]
pub fn watched_kind(action: &Action) -> Option<&'static str> {
    match action {
        Action::RandomWalk(_)
        | Action::FollowOwner(_)
        | Action::FollowObject(_)
        | Action::Animate { .. } => None,
        Action::PauseConversation(false) => Some("resume_conversation"),
        a => Some(a.kind_name()),
    }
}

impl World {
    fn debug_running_script(&self) -> String {
        self.script
            .as_deref()
            .map(|s| s.current_script().to_string())
            .unwrap_or_default()
    }

    fn debug_tag(&self, owner: ScriptObject) -> String {
        self.script
            .as_deref()
            .and_then(|s| s.obj(owner))
            .map(|o| o.tag.clone())
            .unwrap_or_default()
    }

    fn debug_push_action(
        &mut self,
        owner: ScriptObject,
        action: ActionId,
        kind: &str,
        note: ActionNote,
    ) {
        let record = ActionRecord {
            tick: self.tick.0,
            owner,
            tag: self.debug_tag(owner),
            action: action.0,
            kind: kind.to_owned(),
            note,
        };
        let recent = &mut self.debug.actions.recent;
        recent.push_back(record);
        while recent.len() > ACTIONS_CAPACITY {
            recent.pop_front();
        }
    }

    /// A script queued `id` of `kind` on `owner` (`kind` from
    /// [`watched_kind`]; `None` is not watched).
    pub(crate) fn debug_action_queued(
        &mut self,
        owner: ScriptObject,
        id: ActionId,
        kind: Option<&'static str>,
    ) {
        let Some(kind) = kind else {
            return;
        };
        let by = self.debug_running_script();
        let watched = &mut self.debug.actions.watched;
        watched.insert(
            id,
            Watched {
                owner,
                kind,
                started: false,
            },
        );
        while watched.len() > WATCHED_CAPACITY {
            watched.pop_first();
        }
        self.debug_push_action(owner, id, kind, ActionNote::Queued { by });
    }

    /// A script's action routine refused an action of `kind` on `owner`.
    pub(crate) fn debug_action_refused(
        &mut self,
        owner: ScriptObject,
        kind: Option<&'static str>,
        reason: &str,
    ) {
        let Some(kind) = kind else {
            return;
        };
        let by = self.debug_running_script();
        self.debug_push_action(
            owner,
            ActionId(0),
            kind,
            ActionNote::Refused {
                reason: reason.to_owned(),
                by,
            },
        );
    }

    /// The front of `owner`'s queue is about to finish.
    pub(crate) fn debug_action_done(&mut self, owner: ScriptObject) {
        let front = self
            .script
            .as_deref()
            .and_then(|s| s.obj(owner))
            .and_then(|o| o.actions.front())
            .map(|q| q.id);
        if let Some(id) = front
            && let Some(w) = self.debug.actions.watched.remove(&id)
        {
            self.debug_push_action(owner, id, w.kind, ActionNote::Done);
        }
    }

    /// A clear of `owner`'s queue (`how`: `script`, `engine` or `steer`)
    /// will remove the queued actions `removing` picks.
    pub(crate) fn debug_actions_cleared(
        &mut self,
        owner: ScriptObject,
        how: &str,
        removing: impl Fn(&QueuedAction) -> bool,
    ) {
        if self.debug.actions.watched.is_empty() {
            return;
        }
        let ids: Vec<ActionId> = self
            .script
            .as_deref()
            .and_then(|s| s.obj(owner))
            .map(|o| {
                o.actions
                    .iter()
                    .filter(|q| removing(q))
                    .map(|q| q.id)
                    .collect()
            })
            .unwrap_or_default();
        let by = self.debug_running_script();
        for id in ids {
            if let Some(w) = self.debug.actions.watched.remove(&id) {
                self.debug_push_action(
                    owner,
                    id,
                    w.kind,
                    ActionNote::Cleared {
                        how: how.to_owned(),
                        by: by.clone(),
                    },
                );
            }
        }
    }

    /// End of a step: a watched action that started is noted, and one no
    /// longer in its owner's queue (taken away by a path without its own
    /// note, or with its owner) is noted as gone.
    pub(crate) fn debug_actions_sweep(&mut self) {
        if self.debug.actions.watched.is_empty() {
            return;
        }
        let mut started = Vec::new();
        let mut gone = Vec::new();
        for (id, w) in &self.debug.actions.watched {
            let queued = self
                .script
                .as_deref()
                .and_then(|s| s.obj(w.owner))
                .and_then(|o| o.actions.iter().find(|q| q.id == *id));
            match queued {
                None => gone.push(*id),
                Some(q) if q.started && !w.started => started.push(*id),
                Some(_) => {}
            }
        }
        for id in started {
            if let Some(w) = self.debug.actions.watched.get_mut(&id) {
                w.started = true;
                let (owner, kind) = (w.owner, w.kind);
                self.debug_push_action(owner, id, kind, ActionNote::Started);
            }
        }
        for id in gone {
            if let Some(w) = self.debug.actions.watched.remove(&id) {
                self.debug_push_action(w.owner, id, w.kind, ActionNote::Gone);
            }
        }
    }

    /// After a restore: watch the queued actions of the watched kinds, so
    /// what happens to them after the save is noted too.
    pub(crate) fn debug_actions_watch_queues(&mut self) {
        let Some(s) = self.script.as_deref() else {
            return;
        };
        let mut found = Vec::new();
        let owners = [ScriptObject::Module, ScriptObject::Area]
            .into_iter()
            .chain(s.objects.keys().map(|id| ScriptObject::Entity(*id)));
        for owner in owners {
            if let Some(o) = s.obj(owner) {
                for q in &o.actions {
                    if let Some(kind) = watched_kind(&q.action) {
                        found.push((
                            q.id,
                            Watched {
                                owner,
                                kind,
                                started: q.started,
                            },
                        ));
                    }
                }
            }
        }
        let watched = &mut self.debug.actions.watched;
        watched.clear();
        watched.extend(found);
        while watched.len() > WATCHED_CAPACITY {
            watched.pop_first();
        }
    }

    /// The recent action-queue events, oldest first (ADR-0059 amendment 1).
    #[must_use]
    pub fn debug_actions(&self) -> &VecDeque<ActionRecord> {
        &self.debug.actions.recent
    }

    /// Every object's action queue as it stands: the owner, its tag, and
    /// each queued action's id, kind and whether it started.
    #[must_use]
    pub fn action_queues(&self) -> Vec<QueueView> {
        let Some(s) = self.script.as_deref() else {
            return Vec::new();
        };
        let owners = [ScriptObject::Module, ScriptObject::Area]
            .into_iter()
            .chain(s.objects.keys().map(|id| ScriptObject::Entity(*id)));
        owners
            .filter_map(|owner| {
                let o = s.obj(owner)?;
                if o.actions.is_empty() {
                    return None;
                }
                let list = o
                    .actions
                    .iter()
                    .map(|q| {
                        let kind = match q.action {
                            Action::PauseConversation(false) => "resume_conversation",
                            ref a => a.kind_name(),
                        };
                        QueuedView {
                            id: q.id.0,
                            kind: kind.to_owned(),
                            started: q.started,
                        }
                    })
                    .collect();
                Some(QueueView {
                    owner,
                    tag: o.tag.clone(),
                    actions: list,
                })
            })
            .collect()
    }
}
