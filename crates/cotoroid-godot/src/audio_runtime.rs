// SPDX-License-Identifier: GPL-3.0-or-later

//! Connects engine-free repeat schedules to module sound-object metadata.
//! This remains frontend presentation state and never enters saves or gameplay
//! hashes.

use std::collections::{BTreeMap, BTreeSet};

use cotoroid_protocol::{EntityId, ModuleView};

use crate::audio_schedule::{AudioRepeatCue, AudioSchedule, RepeatSettings, milliseconds_to_ticks};

/// One due sound-object playback, ready for Godot-side resource preparation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ScheduledAudio {
    /// Core entity handle; generation is checked again before playback.
    pub entity: EntityId,
    /// Current frontend slot, corresponding to the module descriptor order.
    pub entity_index: usize,
    /// Playback settings for the cue.
    pub settings: RepeatSettings,
    /// This scheduled repeat.
    pub cue: AudioRepeatCue,
    /// Minimum distance in millimetres.
    pub min_distance_mm: u32,
    /// Maximum distance in millimetres.
    pub max_distance_mm: u32,
    /// Whether Godot should apply positional attenuation.
    pub positional: bool,
    /// Vertical emitter offset in millimetres.
    pub elevation_mm: i32,
}

/// Frontend repeat state for one loaded module.
#[derive(Debug, Default)]
pub(crate) struct AudioRuntime {
    module: Option<String>,
    schedules: BTreeMap<EntityId, AudioSchedule>,
    settings: BTreeMap<EntityId, RepeatSettings>,
    seeds: BTreeMap<EntityId, u64>,
    slots: BTreeMap<EntityId, usize>,
    distances: BTreeMap<EntityId, (u32, u32, bool, i32)>,
}

impl AudioRuntime {
    /// Starts a new frontend audio module lifecycle.
    #[cfg(test)]
    pub(crate) fn reset(&mut self, module: &ModuleView, tick: u64) {
        self.reset_with_live_entities(module, tick, None);
    }

    /// Starts a module lifecycle using the snapshot's current entity set.
    pub(crate) fn reset_with_live_entities(
        &mut self,
        module: &ModuleView,
        tick: u64,
        live_entities: Option<&BTreeSet<EntityId>>,
    ) {
        self.module = Some(module.module.clone());
        self.schedules.clear();
        self.settings.clear();
        self.seeds.clear();
        self.slots.clear();
        self.distances.clear();
        self.reconcile(module, tick, live_entities);
    }

    /// Advances schedules to the authoritative core tick. The caller invokes
    /// this only when the core ran at least one tick, so a held world clock
    /// pauses all module sound-object schedules.
    #[cfg(test)]
    pub(crate) fn advance(&mut self, module: &ModuleView, tick: u64) -> Vec<ScheduledAudio> {
        self.advance_with_live_entities(module, tick, None)
    }

    /// Advances schedules and prunes descriptors absent from the current
    /// snapshot. Module descriptors are static, so they alone cannot tell
    /// whether a content script destroyed an entity.
    pub(crate) fn advance_with_live_entities(
        &mut self,
        module: &ModuleView,
        tick: u64,
        live_entities: Option<&BTreeSet<EntityId>>,
    ) -> Vec<ScheduledAudio> {
        if self.module.as_deref() != Some(module.module.as_str()) {
            self.reset_with_live_entities(module, tick, live_entities);
            return Vec::new();
        }
        self.reconcile(module, tick, live_entities);
        let mut due = Vec::new();
        for (entity, schedule) in &mut self.schedules {
            let Some(settings) = self.settings.get(entity) else {
                continue;
            };
            let Some(&entity_index) = self.slots.get(entity) else {
                continue;
            };
            let Some(&(min_distance_mm, max_distance_mm, positional, elevation_mm)) =
                self.distances.get(entity)
            else {
                continue;
            };
            for cue in schedule.advance(tick, false) {
                due.push(ScheduledAudio {
                    entity: *entity,
                    entity_index,
                    settings: settings.clone(),
                    cue,
                    min_distance_mm,
                    max_distance_mm,
                    positional,
                    elevation_mm,
                });
            }
        }
        due.sort_by_key(|cue| (cue.cue.tick, cue.entity));
        due
    }

    /// Selects the seeded initial clip for one active object. The frontend
    /// measures the loaded stream and calls `playback_started` afterwards.
    pub(crate) fn start(&mut self, entity: EntityId, tick: u64) -> Option<ScheduledAudio> {
        let schedule = self.schedules.get_mut(&entity)?;
        let settings = self.settings.get(&entity)?.clone();
        let entity_index = *self.slots.get(&entity)?;
        let (min_distance_mm, max_distance_mm, positional, elevation_mm) =
            *self.distances.get(&entity)?;
        Some(ScheduledAudio {
            entity,
            entity_index,
            settings,
            cue: schedule.start(tick)?,
            min_distance_mm,
            max_distance_mm,
            positional,
            elevation_mm,
        })
    }

    /// Arm the schedule after a clip begins playing.
    pub(crate) fn playback_started(
        &mut self,
        entity: EntityId,
        start_tick: u64,
        duration_ticks: u64,
        resource_index: usize,
    ) {
        if let Some(schedule) = self.schedules.get_mut(&entity) {
            schedule.playback_started(start_tick, duration_ticks, resource_index);
        }
    }

    /// Changes a sound object's repeat state while retaining its seeded RNG.
    pub(crate) fn set_active(&mut self, entity: EntityId, active: bool) -> bool {
        let Some(schedule) = self.schedules.get_mut(&entity) else {
            return false;
        };
        schedule.set_active(active);
        true
    }

    /// Records a failed resource preparation/load without retrying every
    /// frame. Other playlist entries remain eligible after the normal delay.
    /// A failed single-resource repeating sound is disabled until Play or a
    /// module reset, preventing repeated warnings for the same missing asset.
    pub(crate) fn playback_failed(&mut self, entity: EntityId, tick: u64, resource_index: usize) {
        let Some(schedule) = self.schedules.get_mut(&entity) else {
            return;
        };
        let Some(settings) = self.settings.get(&entity) else {
            return;
        };
        if resource_index >= settings.resources.len() {
            return;
        }
        if settings.resources.len() == 1 && (settings.continuous || settings.looping) {
            schedule.set_active(false);
        } else {
            // The schedule's normal completion callback advances playlist
            // state and arms the next delay. A zero duration represents a
            // clip that never began playing.
            schedule.playback_started(tick, 0, resource_index);
        }
    }

    fn reconcile(
        &mut self,
        module: &ModuleView,
        tick: u64,
        live_entities: Option<&BTreeSet<EntityId>>,
    ) {
        let mut live_ids = Vec::new();
        for (slot, descriptor) in module.entities.iter().enumerate() {
            if live_entities.is_some_and(|entities| !entities.contains(&descriptor.id)) {
                continue;
            }
            let Some(audio) = descriptor.sound_audio.as_ref() else {
                continue;
            };
            let entity = descriptor.id;
            let settings = settings_from_view(audio);
            live_ids.push(entity);
            let settings_changed = self.settings.get(&entity) != Some(&settings)
                || self.seeds.get(&entity) != Some(&audio.seed);
            if settings_changed {
                self.schedules.insert(
                    entity,
                    AudioSchedule::new(audio.seed, tick, settings.clone()),
                );
                self.settings.insert(entity, settings);
                self.seeds.insert(entity, audio.seed);
            }
            self.slots.insert(entity, slot);
            self.distances.insert(
                entity,
                (
                    audio.min_distance_mm,
                    audio.max_distance_mm,
                    audio.positional,
                    audio.elevation_mm,
                ),
            );
        }
        let live_ids: BTreeSet<_> = live_ids.into_iter().collect();
        self.schedules.retain(|entity, _| live_ids.contains(entity));
        self.settings.retain(|entity, _| live_ids.contains(entity));
        self.seeds.retain(|entity, _| live_ids.contains(entity));
        self.slots.retain(|entity, _| live_ids.contains(entity));
        self.distances.retain(|entity, _| live_ids.contains(entity));
    }
}

fn settings_from_view(audio: &cotoroid_protocol::SoundObjectAudioView) -> RepeatSettings {
    RepeatSettings {
        resources: audio.resources.clone(),
        interval_ticks: milliseconds_to_ticks(audio.interval_ms),
        interval_variation_ticks: milliseconds_to_ticks(audio.interval_variation_ms),
        pitch_variation_permille: audio.pitch_variation_permille,
        volume: audio.volume,
        volume_variation: audio.volume_variation,
        active: audio.active,
        continuous: audio.continuous,
        looping: audio.looping,
        random: audio.random,
        random_position: audio.random_position,
        random_range_x_mm: audio.random_range_x_mm,
        random_range_y_mm: audio.random_range_y_mm,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_protocol::{
        AreaAudioView, EntityDescriptor, EntityKind, Position, SoundObjectAudioView, WalkmeshView,
    };

    fn sound(seed: u64) -> SoundObjectAudioView {
        SoundObjectAudioView {
            resources: vec!["first".into(), "second".into()],
            seed,
            volume: 100,
            volume_variation: 0,
            pitch_variation_permille: 0,
            interval_ms: 100,
            interval_variation_ms: 0,
            min_distance_mm: 1000,
            elevation_mm: 50,
            max_distance_mm: 10_000,
            positional: true,
            active: true,
            continuous: false,
            looping: false,
            random: false,
            random_position: false,
            random_range_x_mm: 0,
            random_range_y_mm: 0,
        }
    }

    fn descriptor(id: EntityId, audio: Option<SoundObjectAudioView>) -> EntityDescriptor {
        EntityDescriptor {
            id,
            kind: EntityKind::Sound,
            tag: None,
            template: None,
            model: None,
            head: None,
            git_index: None,
            sound_audio: audio,
        }
    }

    fn module(name: &str, entities: Vec<EntityDescriptor>) -> ModuleView {
        ModuleView {
            module: name.into(),
            area: format!("{name}_area"),
            rooms: Vec::new(),
            player: EntityId::new(0, 0),
            entry: Position::default(),
            entry_facing: Default::default(),
            entities,
            walkmesh: WalkmeshView::default(),
            polygons: Vec::new(),
            cameras: Vec::new(),
            audio: AreaAudioView::default(),
            lighting: cotoroid_protocol::AreaLightingView::default(),
        }
    }

    fn identity() -> EntityId {
        EntityId::new(7, 2)
    }

    #[test]
    fn starts_with_seeded_initial_cue_and_exact_entity_identity() {
        let view = module("module_a", vec![descriptor(identity(), Some(sound(81)))]);
        let mut runtime = AudioRuntime::default();
        runtime.reset(&view, 10);
        let scheduled = runtime.start(identity(), 10).unwrap();
        let mut direct = AudioSchedule::new(
            81,
            10,
            settings_from_view(view.entities[0].sound_audio.as_ref().unwrap()),
        );
        assert_eq!(scheduled.cue, direct.start(10).unwrap());
        assert_eq!(scheduled.entity, identity());
        assert_eq!(scheduled.entity_index, 0);
        assert_eq!(scheduled.min_distance_mm, 1000);
        assert_eq!(scheduled.max_distance_mm, 10_000);
        assert!(scheduled.positional);
        assert_eq!(scheduled.elevation_mm, 50);
    }

    #[test]
    fn playlist_looping_and_native_continuous_have_distinct_lifecycles() {
        let id = identity();
        let mut looping = sound(4);
        looping.looping = true;
        let mut runtime = AudioRuntime::default();
        let view = module("module_a", vec![descriptor(id, Some(looping))]);
        runtime.reset(&view, 0);
        let initial = runtime.start(id, 0).unwrap();
        runtime.playback_started(id, 0, 1, initial.cue.resource_index);
        let repeat = runtime.advance(&view, 8);
        assert_eq!(repeat.len(), 1);
        assert_eq!(repeat[0].cue.resource_index, 1);

        let mut continuous = sound(5);
        continuous.resources.truncate(1);
        continuous.continuous = true;
        let continuous_view = module("module_b", vec![descriptor(id, Some(continuous))]);
        runtime.reset(&continuous_view, 0);
        let initial = runtime.start(id, 0).unwrap();
        runtime.playback_started(id, 0, 1, initial.cue.resource_index);
        assert!(runtime.advance(&continuous_view, 100).is_empty());
    }

    #[test]
    fn nonloop_playlist_exhausts_and_runtime_stop_suppresses_due_cues() {
        let id = identity();
        let mut runtime = AudioRuntime::default();
        let view = module("module_a", vec![descriptor(id, Some(sound(6)))]);
        runtime.reset(&view, 0);
        let first = runtime.start(id, 0).unwrap();
        runtime.playback_started(id, 0, 1, first.cue.resource_index);
        runtime.set_active(id, false);
        assert!(runtime.advance(&view, 100).is_empty());
        runtime.set_active(id, true);
        let second = runtime.start(id, 100).unwrap();
        assert_eq!(second.cue.resource_index, 1);
        runtime.playback_started(id, 100, 1, second.cue.resource_index);
        assert!(runtime.advance(&view, 200).is_empty());
    }

    #[test]
    fn module_reset_reseeds_playlist_and_clears_previous_pending_time() {
        let id = identity();
        let mut runtime = AudioRuntime::default();
        let view = module("module_a", vec![descriptor(id, Some(sound(7)))]);
        runtime.reset(&view, 0);
        let first = runtime.start(id, 0).unwrap();
        runtime.playback_started(id, 0, 1, first.cue.resource_index);
        assert_eq!(runtime.advance(&view, 8).len(), 1);
        let next_module = module("module_b", vec![descriptor(id, Some(sound(7)))]);
        assert!(runtime.advance(&next_module, 50).is_empty());
        let reset_start = runtime.start(id, 50).unwrap();
        assert_eq!(reset_start.cue.resource_index, first.cue.resource_index);
        assert_eq!(reset_start.entity, id);
    }

    #[test]
    fn reconcile_removes_stale_ids_and_does_not_alias_reused_slot_generation() {
        let old_id = EntityId::new(7, 2);
        let replacement_id = EntityId::new(7, 3);
        let mut runtime = AudioRuntime::default();
        let original = module("module_a", vec![descriptor(old_id, Some(sound(8)))]);
        runtime.reset(&original, 0);
        assert!(runtime.start(old_id, 0).is_some());

        let replacement = module("module_a", vec![descriptor(replacement_id, Some(sound(9)))]);
        assert!(runtime.advance(&replacement, 1).is_empty());
        assert!(runtime.start(old_id, 1).is_none());
        let scheduled = runtime.start(replacement_id, 1).unwrap();
        assert_eq!(scheduled.entity, replacement_id);
        assert_eq!(scheduled.entity_index, 0);
        assert!(!runtime.schedules.contains_key(&old_id));
        assert!(!runtime.set_active(old_id, false));
    }

    #[test]
    fn live_snapshot_prunes_destroyed_sound_descriptors() {
        let id = identity();
        let view = module("module_a", vec![descriptor(id, Some(sound(12)))]);
        let live = BTreeSet::from([id]);
        let mut runtime = AudioRuntime::default();
        runtime.reset_with_live_entities(&view, 0, Some(&live));
        assert!(runtime.start(id, 0).is_some());

        // Static ModuleView descriptors remain after destruction. The latest
        // world snapshot is the source of truth for schedule lifetime.
        let destroyed = BTreeSet::new();
        assert!(
            runtime
                .advance_with_live_entities(&view, 1, Some(&destroyed))
                .is_empty()
        );
        assert!(runtime.start(id, 1).is_none());
        assert!(!runtime.schedules.contains_key(&id));
    }

    #[test]
    fn failed_playlist_entry_is_skipped_and_repeating_single_clip_is_disabled() {
        let id = identity();
        let mut runtime = AudioRuntime::default();
        let view = module("module_a", vec![descriptor(id, Some(sound(10)))]);
        runtime.reset(&view, 0);
        let first = runtime.start(id, 0).unwrap();
        runtime.playback_failed(id, 0, first.cue.resource_index);
        let next = runtime.advance(&view, 7);
        assert_eq!(next.len(), 1);
        assert_eq!(next[0].cue.resource_index, 1);

        let mut single = sound(11);
        single.resources.truncate(1);
        single.looping = true;
        let single_view = module("module_b", vec![descriptor(id, Some(single))]);
        runtime.reset(&single_view, 0);
        let missing = runtime.start(id, 0).unwrap();
        runtime.playback_failed(id, 0, missing.cue.resource_index);
        assert!(runtime.advance(&single_view, 100).is_empty());
        assert!(runtime.start(id, 100).is_none());
        runtime.set_active(id, true);
        assert!(runtime.start(id, 101).is_some());
    }
}
