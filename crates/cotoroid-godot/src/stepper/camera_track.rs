// SPDX-License-Identifier: GPL-3.0-or-later

//! The content camera directive in force (ADR-0029 amendment 1). The core
//! emits a `DialogueCamera` event for each entered entry; the stepper keeps
//! the latest one with the tick it was emitted at and the node it belongs
//! to, so the frontend can place a camera from it and play a camera
//! animation at the core's time. Presentation only: it decides nothing and
//! is never saved.

use cotoroid_protocol::{CameraShot, CoreEvent, Tick};

use super::Stepper;

/// The directive of the current entry.
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveShot {
    /// The directive.
    pub shot: CameraShot,
    /// The tick the core emitted it at (the entry was entered then).
    pub tick: Tick,
    /// The number of the conversation node it belongs to (0 before the
    /// first node event).
    pub node: u64,
    /// (v15) Playback ticks elapsed.
    pub elapsed_playback_ticks: u64,
}

/// What the stepper remembers about content cameras.
#[derive(Debug, Default)]
pub(super) struct CameraTrack {
    pub(super) active: Option<ActiveShot>,
    /// Directives seen so far (a frontend places a new shot when this
    /// changes).
    pub(super) serial: u64,
    /// The latest node entered.
    pub(super) node: u64,
}

impl CameraTrack {
    /// (v15) Hydrate active shot from snapshot active camera directive.
    pub(super) fn hydrate(&mut self, active_cam: &cotoroid_protocol::ActiveCameraView) {
        self.serial += 1;
        self.node = active_cam.node.0;
        self.active = Some(ActiveShot {
            shot: active_cam.shot.clone(),
            tick: active_cam.start_tick,
            node: active_cam.node.0,
            elapsed_playback_ticks: active_cam.elapsed_playback_ticks,
        });
    }

    /// (v15) Synchronizes active camera directive with latest snapshot.
    pub(super) fn sync(&mut self, active_cam: Option<&cotoroid_protocol::ActiveCameraView>) {
        if let Some(cam) = active_cam {
            if let Some(active) = self.active.as_mut()
                && active.node == cam.node.0
            {
                active.elapsed_playback_ticks = cam.elapsed_playback_ticks;
                return;
            }
            self.hydrate(cam);
        } else {
            self.active = None;
        }
    }
}

impl Stepper {
    /// Follows the camera directives of one tick's events.
    pub(super) fn note_camera_events(&mut self, events: &[CoreEvent]) {
        for event in events {
            match event {
                CoreEvent::DialogueNodeEntered { node, .. } => self.camera.node = node.0,
                CoreEvent::DialogueCamera { tick, shot, .. } => {
                    self.camera.serial += 1;
                    self.camera.active = Some(ActiveShot {
                        shot: shot.clone(),
                        tick: *tick,
                        node: self.camera.node,
                        elapsed_playback_ticks: 0,
                    });
                }
                // The conversation is over, or its entity handles are void.
                CoreEvent::DialogueEnded { .. } | CoreEvent::ModuleChanged { .. } => {
                    self.camera.active = None;
                }
                _ => {}
            }
        }
    }

    /// The directive of the current entry, until the conversation ends.
    #[must_use]
    pub fn camera_shot(&self) -> Option<&ActiveShot> {
        self.camera.active.as_ref()
    }

    /// How many directives the core has given (0 before the first).
    #[must_use]
    pub fn camera_shot_serial(&self) -> u64 {
        self.camera.serial
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stepper::StepperConfig;
    use cotoroid_protocol::{
        ConversationId, DialogueEndReason, DialogueNodeId, DialogueText, NodeTiming,
    };

    fn entered(tick: u64, node: u64) -> CoreEvent {
        CoreEvent::DialogueNodeEntered {
            tick: Tick(tick),
            conversation: ConversationId(1),
            node: DialogueNodeId(node),
            entry: 0,
            speaker: None,
            listener: None,
            text: DialogueText::default(),
            tokens: Vec::new(),
            replies: Vec::new(),
            voice_resref: None,
            lip_resrefs: Vec::new(),
            ticks: 100,
            timing: NodeTiming::CameraAnimation,
        }
    }

    fn camera(tick: u64, angle: u32) -> CoreEvent {
        CoreEvent::DialogueCamera {
            tick: Tick(tick),
            conversation: ConversationId(1),
            shot: CameraShot {
                angle,
                camera_id: None,
                static_camera: None,
                animation: Some(1200),
                model: Some("cam".into()),
                field_of_view_millideg: Some(34_500),
                video_effect: None,
                camera_height_offset_mm: None,
                target_height_offset_mm: None,
                cycled_angle: None,
                old_hit_check: false,
                speaker_pullback_mm: None,
                listener_pullback_mm: None,
                reply_wait: false,
            },
        }
    }

    #[test]
    fn a_directive_is_kept_with_its_tick_and_node_until_the_conversation_ends() {
        let mut stepper = Stepper::new(StepperConfig::new(1));
        assert!(stepper.camera_shot().is_none());
        assert_eq!(stepper.camera_shot_serial(), 0);
        stepper.note_camera_events(&[entered(8, 3), camera(8, 4)]);
        let active = stepper.camera_shot().expect("a directive");
        assert_eq!(active.tick, Tick(8));
        assert_eq!(active.node, 3, "the node entered just before the directive");
        assert_eq!(active.shot.angle, 4);
        assert_eq!(stepper.camera_shot_serial(), 1);
        // The next entry replaces it and the serial counts it.
        stepper.note_camera_events(&[entered(306, 4), camera(306, 6)]);
        let active = stepper.camera_shot().expect("a directive");
        assert_eq!(
            (active.tick, active.node, active.shot.angle),
            (Tick(306), 4, 6)
        );
        assert_eq!(stepper.camera_shot_serial(), 2);
        // The conversation ends: the camera goes back to the player; the
        // serial keeps counting.
        stepper.note_camera_events(&[CoreEvent::DialogueEnded {
            tick: Tick(500),
            conversation: ConversationId(1),
            reason: DialogueEndReason::Finished,
        }]);
        assert!(stepper.camera_shot().is_none());
        assert_eq!(stepper.camera_shot_serial(), 2);
    }

    #[test]
    fn events_of_other_kinds_change_nothing() {
        let mut stepper = Stepper::new(StepperConfig::new(1));
        stepper.note_camera_events(&[entered(8, 3), camera(8, 4)]);
        stepper.note_camera_events(&[CoreEvent::DialogueAwaitingReply {
            tick: Tick(9),
            conversation: ConversationId(1),
            node: DialogueNodeId(3),
        }]);
        assert_eq!(stepper.camera_shot().map(|a| a.node), Some(3));
        assert_eq!(stepper.camera_shot_serial(), 1);
    }
}
