// SPDX-License-Identifier: GPL-3.0-or-later

//! Which stunt variant models the loaded module's conversations may stage, so
//! that a frontend can resolve (and convert) them while the module loads
//! instead of at the first cutscene.
//!
//! Nothing here changes the world. Best effort: a participant the module does
//! not hold (an `owner`, or a creature that only arrives later) is left out.

use std::collections::BTreeSet;

use cotoroid_core::World;
use cotoroid_formats::dlg::Dlg;

/// The `body|stunt` pairs of the staged conversations in `dialogues`, each
/// given with whether it stages its actors (`LoadedDialogue::stages_actors`).
/// `models_of` gives the models a participant tag (lowercase) is shown with
/// (body, head), empty when no such entity is known.
#[must_use]
pub fn stunt_pairs<'a>(
    dialogues: impl IntoIterator<Item = (&'a Dlg, bool)>,
    models_of: &dyn Fn(&str) -> Vec<String>,
) -> BTreeSet<String> {
    let mut pairs = BTreeSet::new();
    for (dlg, stages) in dialogues {
        if !stages {
            continue;
        }
        for stunt in &dlg.stunts {
            let named = stunt
                .stunt_model
                .as_ref()
                .map(|r| r.as_str().trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty());
            let Some(tag) = stunt
                .participant
                .as_deref()
                .map(|t| t.trim().to_ascii_lowercase())
                .filter(|t| !t.is_empty())
            else {
                continue;
            };
            let models: Vec<String> = models_of(&tag)
                .into_iter()
                .map(|m| m.trim().to_ascii_lowercase())
                .filter(|m| !m.is_empty())
                .collect();
            // An entry that names no stunt model is staged with the
            // participant's own body model (ADR-0033 amendment 3): the first
            // model `models_of` gives (body, then head).
            let Some(stunt_model) = named.or_else(|| models.first().cloned()) else {
                continue;
            };
            for model in models {
                pairs.insert(format!("{model}|{stunt_model}"));
            }
        }
    }
    pairs
}

/// The models entity `id` is shown with: its body (the worn armour's, else the
/// descriptor's, as `armour_bodies.gd` `shown_model`) and its head.
fn shown_models(world: &World, id: cotoroid_protocol::EntityId) -> Vec<String> {
    let Some(view) = world.module_view() else {
        return Vec::new();
    };
    let descriptor = view.entities.iter().find(|d| d.id == id);
    let mut out = Vec::new();
    match world.body_appearance(id).map(|b| b.model) {
        Some(body) => out.push(body),
        None => out.extend(descriptor.and_then(|d| d.model.clone())),
    }
    out.extend(descriptor.and_then(|d| d.head.clone()));
    out
}

/// The stunt pairs of `world`'s conversations.
#[must_use]
pub fn world_stunt_pairs(world: &World) -> BTreeSet<String> {
    let (Some(library), Some(view)) = (world.dialogue_library(), world.module_view()) else {
        return BTreeSet::new();
    };
    let player = world.player();
    let models_of = |tag: &str| -> Vec<String> {
        // Same resolution as the core's: `player` is the player, anything else
        // the entities holding that tag (`owner` is only known at run time).
        if tag == "player" {
            return player.map(|p| shown_models(world, p)).unwrap_or_default();
        }
        if tag == "owner" {
            return Vec::new();
        }
        view.entities
            .iter()
            .filter(|d| {
                d.tag
                    .as_deref()
                    .is_some_and(|t| t.eq_ignore_ascii_case(tag))
            })
            .flat_map(|d| shown_models(world, d.id))
            .collect()
    };
    stunt_pairs(
        library
            .dialogues()
            .values()
            .map(|d| (&d.dlg, d.stages_actors())),
        &models_of,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::dlg::DlgStunt;
    use cotoroid_formats::gff::ResRef;

    fn stunt(participant: &str, model: &str) -> DlgStunt {
        DlgStunt {
            participant: Some(participant.into()),
            stunt_model: Some(ResRef::new(model)),
            ..DlgStunt::default()
        }
    }

    fn cut(stunts: Vec<DlgStunt>) -> Dlg {
        let mut d = Dlg::default();
        d.header.animated_cut = Some(1);
        d.stunts = stunts;
        d
    }

    #[test]
    fn pairs_are_sorted_deduplicated_and_skip_what_is_unknown() {
        let a = cut(vec![
            stunt("Bastila", "ste_a"),
            stunt("PLAYER", "ste_b"),
            stunt("owner", "ste_c"),
            stunt("nobody", "ste_d"),
        ]);
        let b = cut(vec![stunt("bastila", "ste_a")]);
        let plain = Dlg {
            stunts: vec![stunt("bastila", "ste_z")],
            ..Dlg::default()
        };
        let models = |tag: &str| match tag {
            "bastila" => vec!["P_BastilaBody".to_string(), "p_bastilah".to_string()],
            "player" => vec!["p_male".to_string()],
            _ => Vec::new(),
        };
        let pairs = stunt_pairs(
            [
                (&a, a.header.stages_stunt_actors()),
                (&b, b.header.stages_stunt_actors()),
                (&plain, false),
            ],
            &models,
        );
        assert_eq!(
            pairs.into_iter().collect::<Vec<_>>(),
            ["p_bastilabody|ste_a", "p_bastilah|ste_a", "p_male|ste_b"]
        );
        // A conversation staged by its area-space stunt model alone (ADR-0033
        // amendment 2) is prefetched like the flagged ones.
        let pairs = stunt_pairs([(&plain, true)], &models);
        assert_eq!(
            pairs.into_iter().collect::<Vec<_>>(),
            ["p_bastilabody|ste_z", "p_bastilah|ste_z"]
        );
        assert!(stunt_pairs([], &models).is_empty());
    }

    /// ADR-0033 amendment 3: an entry that names no stunt model is staged with
    /// the participant's own body model, so its pairs are made with that.
    #[test]
    fn an_entry_without_a_stunt_model_pairs_with_the_own_body() {
        let blank = DlgStunt {
            participant: Some("Dodonna".into()),
            stunt_model: Some(ResRef::new("")),
            ..DlgStunt::default()
        };
        let none = DlgStunt {
            participant: Some("Dodonna".into()),
            stunt_model: None,
            ..DlgStunt::default()
        };
        let models = |tag: &str| match tag {
            "dodonna" => vec!["C_HoloDodonna".to_string(), "c_holohead".to_string()],
            _ => Vec::new(),
        };
        let a = cut(vec![blank, none, stunt("nobody", "")]);
        let pairs = stunt_pairs([(&a, true)], &models);
        assert_eq!(
            pairs.into_iter().collect::<Vec<_>>(),
            ["c_holododonna|c_holododonna", "c_holohead|c_holododonna"]
        );
    }
}
