// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeMap, BTreeSet};

use cotoroid_content::plot::{NodeId, PlotGraph};
use cotoroid_protocol::{EntityId, EntityKind, ModuleView};

/// Maps between static plot graph nodes and runtime entities in the live world.
#[derive(Debug, Default)]
pub struct EntityBinder {
    /// Active module name.
    current_module: String,
    /// Live entity set from the latest module view.
    live_entities: BTreeSet<EntityId>,
    /// Cached bindings from graph node to live entities.
    cache: BTreeMap<NodeId, Vec<EntityId>>,
}

impl EntityBinder {
    /// Create a new empty entity binder.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Refresh the binder with the latest `ModuleView`.
    /// Invalidates caches on module transitions or when the live entity set changes.
    pub fn refresh(&mut self, module: &ModuleView) {
        if self.current_module != module.module {
            self.cache.clear();
            self.current_module = module.module.clone();
            self.live_entities = module.entities.iter().map(|e| e.id).collect();
            return;
        }

        let new_live: BTreeSet<EntityId> = module.entities.iter().map(|e| e.id).collect();
        if new_live != self.live_entities {
            // Live entity set changed: remove any stale cached entity handles.
            self.cache.retain(|_, handles| {
                handles.retain(|id| new_live.contains(id));
                !handles.is_empty()
            });
            // If new entities appeared, clear cache to allow re-evaluation of unbound or expanded nodes.
            if new_live.len() > self.live_entities.len() {
                self.cache.clear();
            }
            self.live_entities = new_live;
        }
    }

    /// Clear all cached bindings explicitly (e.g. after reload or transition).
    pub fn invalidate_all(&mut self) {
        self.cache.clear();
        self.live_entities.clear();
        self.current_module.clear();
    }

    /// Resolve a plot graph node to matching runtime entity handles.
    pub fn resolve_node(
        &mut self,
        graph: &PlotGraph,
        node_id: NodeId,
        module: &ModuleView,
    ) -> Vec<EntityId> {
        if let Some(cached) = self.cache.get(&node_id) {
            return cached.clone();
        }

        let node_name = graph.name(node_id);
        let bound = self.bind_node_internal(graph, node_id, node_name, module);
        if !bound.is_empty() {
            self.cache.insert(node_id, bound.clone());
        }
        bound
    }

    fn bind_node_internal(
        &self,
        graph: &PlotGraph,
        node_id: NodeId,
        node_name: &str,
        module: &ModuleView,
    ) -> Vec<EntityId> {
        // 1. Placed objects: obj:<module>/<kind>#<index> or transition:<module>/<kind>#<index>
        if let Some((target_module, kind_str, git_index)) = parse_placed_object(node_name) {
            if !target_module.eq_ignore_ascii_case(&module.module) {
                return Vec::new();
            }

            let opt_tag = graph.attr(node_id, "tag").map(str::to_ascii_lowercase);
            let opt_template = graph.attr(node_id, "template").map(str::to_ascii_lowercase);

            let mut matches = Vec::new();
            for desc in &module.entities {
                if desc.git_index != Some(git_index) {
                    continue;
                }
                if !kind_matches(&kind_str, desc.kind) {
                    continue;
                }
                // Validate tag and template if specified
                if let Some(expected_tag) = &opt_tag
                    && let Some(desc_tag) = &desc.tag
                    && !desc_tag.eq_ignore_ascii_case(expected_tag)
                {
                    continue;
                }
                if let Some(expected_template) = &opt_template
                    && let Some(desc_template) = &desc.template
                    && !desc_template.eq_ignore_ascii_case(expected_template)
                {
                    continue;
                }
                matches.push(desc.id);
            }
            return matches;
        }

        // 2. References lacking GIT identity (templates, tags, runtime objects)
        let opt_kind = graph.attr(node_id, "kind");
        let opt_tag = graph.attr(node_id, "tag").map(str::to_ascii_lowercase);
        let opt_template = graph
            .attr(node_id, "template")
            .map(str::to_ascii_lowercase)
            .or_else(|| parse_template_name(node_name));

        if opt_tag.is_none() && opt_template.is_none() && opt_kind.is_none() {
            return Vec::new();
        }

        let mut matches = Vec::new();
        for desc in &module.entities {
            if let Some(kind_str) = opt_kind
                && !kind_matches(kind_str, desc.kind)
            {
                continue;
            }

            match (&opt_tag, &opt_template) {
                (Some(expected_tag), Some(expected_template)) => {
                    let tag_match = desc
                        .tag
                        .as_deref()
                        .is_some_and(|t| t.eq_ignore_ascii_case(expected_tag));
                    let template_match = desc
                        .template
                        .as_deref()
                        .is_some_and(|t| t.eq_ignore_ascii_case(expected_template));
                    if tag_match && template_match {
                        matches.push(desc.id);
                    }
                }
                (Some(expected_tag), None) => {
                    if desc
                        .tag
                        .as_deref()
                        .is_some_and(|t| t.eq_ignore_ascii_case(expected_tag))
                    {
                        matches.push(desc.id);
                    }
                }
                (None, Some(expected_template)) => {
                    if desc
                        .template
                        .as_deref()
                        .is_some_and(|t| t.eq_ignore_ascii_case(expected_template))
                    {
                        matches.push(desc.id);
                    }
                }
                (None, None) => {}
            }
        }

        // Sort duplicates by full EntityId (index, then generation)
        matches.sort();
        matches
    }
}

/// Matches kind string to EntityKind.
#[must_use]
pub fn kind_matches(kind: &str, entity_kind: EntityKind) -> bool {
    match kind {
        "creature" => entity_kind == EntityKind::Creature,
        "door" => entity_kind == EntityKind::Door,
        "placeable" => entity_kind == EntityKind::Placeable,
        "waypoint" => entity_kind == EntityKind::Waypoint,
        "trigger" => entity_kind == EntityKind::Trigger,
        "sound" => entity_kind == EntityKind::Sound,
        "encounter" => entity_kind == EntityKind::Encounter,
        "store" => entity_kind == EntityKind::Store,
        "camera" => entity_kind == EntityKind::Camera,
        _ => false,
    }
}

fn parse_placed_object(name: &str) -> Option<(String, String, u32)> {
    let rest = name
        .strip_prefix("obj:")
        .or_else(|| name.strip_prefix("transition:"))?;

    let (module, kind_and_idx) = rest.split_once('/')?;
    let (kind, idx_str) = kind_and_idx.split_once('#')?;
    let idx = idx_str.parse::<u32>().ok()?;
    Some((module.to_ascii_lowercase(), kind.to_ascii_lowercase(), idx))
}

fn parse_template_name(name: &str) -> Option<String> {
    let rest = name.strip_prefix("template:")?;
    let (stem_and_ext, _) = rest.split_once('@').unwrap_or((rest, ""));
    let (stem, _) = stem_and_ext.split_once('.').unwrap_or((stem_and_ext, ""));
    Some(stem.to_ascii_lowercase())
}
