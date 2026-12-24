// SPDX-License-Identifier: GPL-3.0-or-later

//! Conversation cameras as content data (ADR-0029
//! amendment 1; `specs/presentation.md` section 8).
//!
//! The core never places a camera, but it owns two facts about the cameras
//! of a conversation:
//!
//! * **Timing.** An entry that waits for its camera animation lasts that
//!   animation's length, read from the camera model's MDL at load
//!   ([`camera_animation_name`], `LoadedDialogue::camera_animation_ticks`).
//!   reone does exactly this (`Conversation::scheduleEndOfEntry`: with a
//!   camera model and the `waitAnimFinish` wait flag, the entry lasts the
//!   animation `cut%03dw` of the `CameraAnimation` id minus 1200 plus 1);
//!   KotOR.js reaches the same result for an animated cutscene (the entry is
//!   complete when its camera animation is).
//! * **Static cameras.** The GIT `CameraList` entries a frontend places a
//!   camera from ([`static_camera_view`]), in fixed point.
//!
//! Nothing here names a tag, a resref or a module of the game.

use cotoroid_formats::git::{GitObject, GitOrientation};
use cotoroid_protocol::{EntityId, Position, StaticCameraView};

use crate::geometry::{quantise_mm, round_half_even};

/// `WaitFlags` bit: the entry waits for its animation to finish (reone
/// `Dialog::WaitFlags::waitAnimFinish`).
pub const WAIT_ANIM_FINISH: u32 = 1;

/// `WaitFlags` value 2: the entry waits for its voice-over to finish
/// (a voiced entry with no flags gets it at load).
pub const WAIT_VOICE: u32 = 2;

/// `WaitFlags` value 8: "wait for fade". The line starts with its fade as
/// any line does, but does not end while a screen fade is still running
/// (correcting).
pub const WAIT_FADE: u32 = 8;

/// `WaitFlags` value 16: the explicit `Delay` times the line instead of the
/// voice-over (any `Delay` but none sets it at load).
pub const WAIT_DELAY: u32 = 16;

/// The `WaitFlags` bits the engine knows; any other bit is counted
/// (`wait_flags_unread`).
pub const WAIT_FLAGS_KNOWN: u32 = WAIT_ANIM_FINISH | WAIT_VOICE | WAIT_FADE | WAIT_DELAY;

/// The `CameraAngle` of a placed (static) camera: it takes the area camera's
/// own offsets and field of view.
pub const PLACED_CAMERA_ANGLE: u32 = 6;

/// The angle of a node whose shot is its camera animation.
pub const ANIMATED_CAMERA_ANGLE: u32 = 4;

/// The angle that holds the framing as it is: no procedural cut, so the video
/// effect stays too (clause 1).
pub const HELD_CAMERA_ANGLE: u32 = 5;

/// Camera animation ids `[1000..=1727]` run a camera-model animation, which
/// replaces dynamic framing.
const CAMERA_ANIMATION_IDS: std::ops::RangeInclusive<u16> = 1000..=1727;

/// Whether an entry's shot is dynamic framing: any angle but the placed
/// camera, with no camera animation running. Only then do `CamHeightOffset`
/// and `TarHeightOffset` apply, and the shot is 55 degrees whatever
/// `CamFieldOfView` holds.
#[must_use]
pub fn is_dynamic_framing(angle: u32, animation: Option<u16>) -> bool {
    angle != PLACED_CAMERA_ANGLE
        && !animation
            .filter(|a| *a != u16::MAX && *a != 0)
            .is_some_and(|a| CAMERA_ANIMATION_IDS.contains(&a))
}

/// The camera animation a shot plays: the node's
/// `CameraAnimation` when it lies in 1000 to 1727 and `animated_cut` holds
/// (the conversation is marked `AnimatedCut` and the shot is not the
/// reply-wait shot, or the game plays it for angle 4), else none.
#[must_use]
pub fn played_camera_animation(animation: Option<u16>, animated_cut: bool) -> Option<u16> {
    animation.filter(|a| animated_cut && CAMERA_ANIMATION_IDS.contains(a))
}

/// Whether `WaitFlags` bit 16 selects the explicit `Delay` for the line: a
/// `Delay` the engine reads as seconds (neither none nor 0) sets it at load
/// and so does the bit itself when such a `Delay` exists.
#[must_use]
pub fn explicit_delay(delay: Option<u32>, _wait_flags: Option<u32>) -> bool {
    delay.is_some_and(|d| d != super::DELAY_NONE && d != 0)
}

/// Whether a camera animation id names no clip of the camera model, so that
/// the camera goes on with the clip it is playing: 1000 to 1199 and 1400 to
/// 1727 are the numbers of the actors' clips (`cut%03d`, `cut%03dl`), and a
/// camera model only has `cut%03dw` (ADR-0029 amendment 29).
#[must_use]
pub fn goes_on_with_the_clip(id: u16) -> bool {
    CAMERA_ANIMATION_IDS.contains(&id) && !(CAMERA_ANIMATION_BASE..CAMERA_CLIPS_END).contains(&id)
}

/// First `CameraAnimation` id of a camera model's `cut%03dw` animations
/// (reone and KotOR.js: the id minus 1200, plus 1, is the animation's
/// number).
pub const CAMERA_ANIMATION_BASE: u16 = 1200;

/// The first id after those of the `cut%03dw` animations.
const CAMERA_CLIPS_END: u16 = 1400;

/// The widest field of view (degrees) a shot may carry; wider values are
/// content errors and are dropped.
const MAX_FOV_DEG: f32 = 179.0;

/// The name (lowercase) of the camera model's animation for a
/// `CameraAnimation` id, or `None` for an id below [`CAMERA_ANIMATION_BASE`].
#[must_use]
pub fn camera_animation_name(id: u16) -> Option<String> {
    let number = id.checked_sub(CAMERA_ANIMATION_BASE)?;
    Some(format!("cut{:03}w", u32::from(number) + 1))
}

/// A `CamFieldOfView` in degrees as thousandths of a degree: `None` for a
/// value that is not finite, not positive or not below 179 degrees (an
/// unset field is 0 in content).
#[must_use]
pub fn field_of_view_millideg(degrees: f32) -> Option<u32> {
    if !degrees.is_finite() || degrees <= 0.0 || degrees >= MAX_FOV_DEG {
        return None;
    }
    u32::try_from(quantise_mm(degrees)).ok()
}

/// A `CamHeightOffset` or `TarHeightOffset` in metres as millimetres: `None`
/// for a value that is not finite or rounds to zero (an unset field is 0 in
/// content, and no offset needs no field on the shot). Limited to 100 m.
#[must_use]
pub fn height_offset_mm(metres: f32) -> Option<i32> {
    if !metres.is_finite() {
        return None;
    }
    let mm = quantise_mm(metres.clamp(-100.0, 100.0));
    (mm != 0).then_some(mm)
}

/// A value in `[-1e3, 1e3]` as millionths, ties to even; non-finite values
/// are 0.
fn micro(value: f32) -> i32 {
    if !value.is_finite() {
        return 0;
    }
    let v = f64::from(value).clamp(-1_000.0, 1_000.0) * 1_000_000.0;
    i32::try_from(round_half_even(v)).unwrap_or(0)
}

/// The static-camera view of a GIT `CameraList` entry, with the entity the
/// core made for it. `None` when the entry has no `CameraID`.
#[must_use]
pub fn static_camera_view(
    entity: EntityId,
    object: &GitObject,
    position: Position,
) -> Option<StaticCameraView> {
    let camera_id = i32::try_from(object.fields.get_integer("CameraID")?).ok()?;
    let float = |label: &str| object.fields.get_float(label).unwrap_or(0.0);
    let orientation = match object.orientation {
        GitOrientation::Quaternion(q) => q.map(micro),
        // Identity in file order (w first), as an absent field reads.
        _ => [1_000_000, 0, 0, 0],
    };
    Some(StaticCameraView {
        entity,
        camera_id,
        position,
        height_mm: quantise_mm(float("Height")),
        pitch_millideg: quantise_mm(float("Pitch")),
        field_of_view_millideg: field_of_view_millideg(float("FieldOfView"))
            .and_then(|f| i32::try_from(f).ok())
            .unwrap_or(0),
        orientation_micro: orientation,
    })
}

/// The dynamic angles a conversation cycles through for nodes with
/// `CameraAngle` 0.
const CYCLE_TABLE: [u32; 19] = [1, 3, 1, 3, 2, 2, 1, 3, 1, 2, 1, 2, 1, 3, 2, 3, 1, 1, 1];

/// Last index of [`CYCLE_TABLE`].
const CYCLE_LAST: i32 = 18;

/// The shot cycle of one conversation: a cursor into a
/// 19-entry angle table, moved by a fixed step at every camera cut. Seeded
/// from the DLG resref, so the same conversation always cuts the same way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ShotCycle {
    cursor: u8,
    step: u8,
    increment: bool,
    first_entry: bool,
    first_reply: bool,
}

impl ShotCycle {
    /// The cycle of a conversation named `resref` (lowercase ASCII):
    /// `h = sum((10^i + 1) * byte[i]) mod 2^32`, cursor `h % 19`, step
    /// `h % 5 + 1`, direction the low bit of `h` (1 increments).
    #[must_use]
    pub fn seeded(resref: &str) -> Self {
        let mut h: u64 = 0;
        let mut power: u64 = 1;
        for b in resref.bytes() {
            h = h.wrapping_add(power.wrapping_add(1).wrapping_mul(u64::from(b)));
            power = power.wrapping_mul(10);
        }
        let h = h & 0xFFFF_FFFF;
        Self {
            cursor: u8::try_from(h % 19).unwrap_or(0),
            step: u8::try_from(h % 5 + 1).unwrap_or(1),
            increment: h & 1 == 1,
            first_entry: true,
            first_reply: true,
        }
    }

    /// One camera cut: reads the table at the cursor, moves the cursor (one
    /// wrap, not a modulo) and returns the angle the cut uses. `authored` is
    /// the node's `CameraAngle`; only 0 takes the cycle's angle (2 for the
    /// first entry cut and the first reply-wait cut), and any value clears the
    /// matching first-cut flag. `reply` is true for a prepared reply list: the
    /// reply-wait cut, or a single blank reply the core takes by itself (
    /// that list takes its slot although no shot is shown).
    pub fn cut(&mut self, authored: u32, reply: bool) -> u32 {
        let table = CYCLE_TABLE
            .get(usize::from(self.cursor))
            .copied()
            .unwrap_or(1);
        let mut cursor = i32::from(self.cursor);
        let step = i32::from(self.step);
        cursor += if self.increment { step } else { -step };
        if cursor > CYCLE_LAST {
            cursor = 0;
        }
        if cursor < 0 {
            cursor = CYCLE_LAST;
        }
        self.cursor = u8::try_from(cursor).unwrap_or(0);
        let flag = if reply {
            &mut self.first_reply
        } else {
            &mut self.first_entry
        };
        let first = std::mem::take(flag);
        if authored != 0 {
            authored
        } else if first {
            2
        } else {
            table
        }
    }
}

/// `CU_PB_Range` of one `dialoganimations.2da` cell in millimetres: `None`
/// for an absent, unparseable, non-finite or zero value.
#[must_use]
pub fn pullback_mm(cell: &str) -> Option<i32> {
    let metres: f32 = cell.trim().parse().ok()?;
    height_offset_mm(metres)
}

/// The `Animation` of an `AnimList` entry as a `dialoganimations.2da` row:
/// ids of 10000 and up name row `id - 10000`.
#[must_use]
pub fn dialog_animation_row(animation: u16) -> Option<u32> {
    u32::from(animation).checked_sub(10_000)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::gff::{Struct, Value};
    use cotoroid_formats::git::GitKind;

    fn camera(fields: Vec<(&str, Value)>, orientation: GitOrientation) -> GitObject {
        let mut s = Struct::new(0);
        for (label, value) in fields {
            s.push(label, value);
        }
        GitObject {
            kind: GitKind::Camera,
            index: 0,
            template: None,
            tag: None,
            position: [1.0, 2.0, 3.0],
            orientation,
            geometry: Vec::new(),
            spawn_points: Vec::new(),
            fields: s,
        }
    }

    #[test]
    fn animation_names_follow_the_id() {
        assert_eq!(camera_animation_name(1200).as_deref(), Some("cut001w"));
        assert_eq!(camera_animation_name(1209).as_deref(), Some("cut010w"));
        assert_eq!(camera_animation_name(1212).as_deref(), Some("cut013w"));
        assert_eq!(camera_animation_name(1399).as_deref(), Some("cut200w"));
        assert_eq!(camera_animation_name(1199), None);
        assert_eq!(camera_animation_name(0), None);
        assert_eq!(
            camera_animation_name(u16::MAX).as_deref(),
            Some("cut64336w")
        );
    }

    #[test]
    fn field_of_view_is_fixed_point_and_validated() {
        assert_eq!(field_of_view_millideg(34.5), Some(34_500));
        assert_eq!(field_of_view_millideg(55.0), Some(55_000));
        assert_eq!(field_of_view_millideg(0.0), None);
        assert_eq!(field_of_view_millideg(-3.0), None);
        assert_eq!(field_of_view_millideg(f32::NAN), None);
        assert_eq!(field_of_view_millideg(f32::INFINITY), None);
        assert_eq!(field_of_view_millideg(179.0), None);
    }

    #[test]
    fn dynamic_framing_excludes_placed_cameras_and_camera_animations() {
        for angle in [0, 1, 2, 3, 4, 5, 7] {
            assert!(is_dynamic_framing(angle, None), "{angle}");
            assert!(is_dynamic_framing(angle, Some(u16::MAX)), "{angle}");
            assert!(is_dynamic_framing(angle, Some(0)), "{angle}");
        }
        assert!(!is_dynamic_framing(PLACED_CAMERA_ANGLE, None));
        assert!(!is_dynamic_framing(4, Some(1000)));
        assert!(!is_dynamic_framing(4, Some(1727)));
        assert!(is_dynamic_framing(4, Some(1728)));
        assert!(is_dynamic_framing(4, Some(999)));
    }

    #[test]
    fn only_a_usable_delay_selects_the_explicit_delay() {
        assert!(explicit_delay(Some(3), None));
        assert!(!explicit_delay(
            Some(super::super::DELAY_NONE),
            Some(WAIT_DELAY)
        ));
        assert!(!explicit_delay(Some(0), None));
        assert!(!explicit_delay(None, Some(0)));
    }

    #[test]
    fn height_offsets_are_millimetres_and_zero_is_none() {
        assert_eq!(height_offset_mm(0.8), Some(800));
        assert_eq!(height_offset_mm(-0.15), Some(-150));
        assert_eq!(height_offset_mm(0.0), None);
        assert_eq!(height_offset_mm(0.0004), None);
        assert_eq!(height_offset_mm(f32::NAN), None);
        assert_eq!(height_offset_mm(f32::INFINITY), None);
        assert_eq!(height_offset_mm(1.0e9), Some(100_000));
    }

    #[test]
    fn a_camera_entry_becomes_a_fixed_point_view() {
        let object = camera(
            vec![
                ("CameraID", Value::Int(17)),
                ("Height", Value::Float(1.5)),
                ("Pitch", Value::Float(-10.0)),
                ("FieldOfView", Value::Float(55.0)),
            ],
            GitOrientation::Quaternion([0.5, -0.5, 0.25, 0.0]),
        );
        let entity = EntityId::new(9, 0);
        let view = static_camera_view(entity, &object, Position::new(1000, 2000, 3000)).unwrap();
        assert_eq!(view.entity, entity);
        assert_eq!(view.camera_id, 17);
        assert_eq!(view.position, Position::new(1000, 2000, 3000));
        assert_eq!(view.height_mm, 1_500);
        assert_eq!(view.pitch_millideg, -10_000);
        assert_eq!(view.field_of_view_millideg, 55_000);
        assert_eq!(view.orientation_micro, [500_000, -500_000, 250_000, 0]);
    }

    #[test]
    fn missing_fields_read_as_zero_and_a_missing_id_is_no_camera() {
        let object = camera(vec![("CameraID", Value::Int(2))], GitOrientation::None);
        let view = static_camera_view(EntityId::new(1, 0), &object, Position::default()).unwrap();
        assert_eq!(
            (
                view.height_mm,
                view.pitch_millideg,
                view.field_of_view_millideg
            ),
            (0, 0, 0)
        );
        assert_eq!(view.orientation_micro, [1_000_000, 0, 0, 0]);
        let none = camera(vec![("Height", Value::Float(1.0))], GitOrientation::None);
        assert!(static_camera_view(EntityId::new(1, 0), &none, Position::default()).is_none());
    }

    #[test]
    fn non_finite_orientation_components_read_as_zero() {
        let object = camera(
            vec![("CameraID", Value::Int(1))],
            GitOrientation::Quaternion([f32::NAN, f32::INFINITY, -1.0, 1.0]),
        );
        let view = static_camera_view(EntityId::new(1, 0), &object, Position::default()).unwrap();
        assert_eq!(view.orientation_micro, [0, 0, -1_000_000, 1_000_000]);
    }

    /// The seed from a made-up resref, computed by hand.
    /// "ac" is 97, 99: h = 2*97 + 11*99 = 1283; 1283 % 19 = 10 (19*67 = 1273),
    /// 1283 % 5 + 1 = 4, odd so the cursor increments.
    #[test]
    fn an_id_outside_the_camera_clips_goes_on_with_the_clip() {
        for id in [1000, 1001, 1199, 1400, 1401, 1727] {
            assert!(goes_on_with_the_clip(id), "{id}");
        }
        for id in [0, 999, 1200, 1201, 1399, 1728, u16::MAX] {
            assert!(!goes_on_with_the_clip(id), "{id}");
        }
    }

    #[test]
    fn a_camera_animation_plays_only_in_range_and_when_marked() {
        assert_eq!(played_camera_animation(Some(1200), true), Some(1200));
        assert_eq!(played_camera_animation(Some(1000), true), Some(1000));
        assert_eq!(played_camera_animation(Some(1727), true), Some(1727));
        assert_eq!(played_camera_animation(Some(1200), false), None);
        assert_eq!(played_camera_animation(Some(999), true), None);
        assert_eq!(played_camera_animation(Some(1728), true), None);
        assert_eq!(played_camera_animation(Some(u16::MAX), true), None);
        assert_eq!(played_camera_animation(None, true), None);
    }

    #[test]
    fn the_cycle_is_seeded_from_the_resref() {
        let c = ShotCycle::seeded("ac");
        assert_eq!((c.cursor, c.step, c.increment), (10, 4, true));
        assert!(c.first_entry && c.first_reply);
        // "ab" is 97, 98: h = 194 + 11*98 = 1272; 1272 % 19 = 18 (19*66 =
        // 1254), 1272 % 5 + 1 = 3, even so it decrements.
        let c = ShotCycle::seeded("ab");
        assert_eq!((c.cursor, c.step, c.increment), (18, 3, false));
        // The empty resref hashes to 0: cursor 0, step 1, decrement.
        let c = ShotCycle::seeded("");
        assert_eq!((c.cursor, c.step, c.increment), (0, 1, false));
        // The longest resref (16 characters) hashes without overflow trouble:
        // the sum is taken modulo 2^32.
        let long = "abcdefghijklmnop";
        let h: u64 = long
            .bytes()
            .enumerate()
            .map(|(i, b)| (10u64.pow(u32::try_from(i).unwrap()) + 1) * u64::from(b))
            .sum::<u64>()
            % (1 << 32);
        let c = ShotCycle::seeded(long);
        assert_eq!(u64::from(c.cursor), h % 19);
        assert_eq!(u64::from(c.step), h % 5 + 1);
        assert_eq!(c.increment, h & 1 == 1);
    }

    /// An incrementing cycle reads the table, moves by its step and wraps to 0
    /// once past the end (one wrap, not a modulo); the first entry cut is
    /// forced to 2.
    #[test]
    fn an_incrementing_cycle_wraps_to_zero() {
        let mut c = ShotCycle::seeded("ac"); // cursor 10, step 4, up
        // First entry cut: authored 0, so 2 whatever the table (1 here).
        assert_eq!(c.cut(0, false), 2);
        assert_eq!(c.cursor, 14);
        assert_eq!(c.cut(0, false), 2); // TABLE[14]
        assert_eq!(c.cursor, 18);
        assert_eq!(c.cut(0, false), 1); // TABLE[18]; 22 > 18 wraps to 0
        assert_eq!(c.cursor, 0);
        assert_eq!(c.cut(0, false), 1); // TABLE[0]; a modulo would read TABLE[3]
        assert_eq!(c.cursor, 4);
        assert_eq!(c.cut(0, false), 2); // TABLE[4]
        assert_eq!(c.cursor, 8);
    }

    /// A decrementing cycle wraps to 18 once below 0.
    #[test]
    fn a_decrementing_cycle_wraps_to_eighteen() {
        let mut c = ShotCycle::seeded("ab"); // cursor 18, step 3, down
        let mut read = Vec::new();
        let mut stands = Vec::new();
        c.first_entry = false;
        for _ in 0..8 {
            read.push(c.cut(0, false));
            stands.push(c.cursor);
        }
        // TABLE at 18, 15, 12, 9, 6, 3, 0 then (0 - 3 wrapped to 18) 18.
        assert_eq!(read, [1, 3, 1, 2, 1, 3, 1, 1]);
        assert_eq!(stands, [15, 12, 9, 6, 3, 0, 18, 15]);
    }

    /// The first entry and the first reply are each forced to 2 once, and the
    /// two flags are separate.
    #[test]
    fn the_first_entry_and_the_first_reply_are_two() {
        let mut c = ShotCycle::seeded("ab"); // TABLE[18] = 1, then 15 -> 3
        assert_eq!(c.cut(0, true), 2); // the first reply (table 1)
        assert!(c.first_entry && !c.first_reply);
        assert_eq!(c.cut(0, false), 2); // the first entry (table 3)
        assert!(!c.first_entry);
        assert_eq!(c.cut(0, true), 1); // a later reply: TABLE[12]
        assert_eq!(c.cut(0, false), 2); // TABLE[9]
    }

    /// A non-zero authored angle keeps its value, clears its flag and still
    /// moves the cursor.
    #[test]
    fn an_authored_angle_clears_the_flag_and_advances() {
        let mut c = ShotCycle::seeded("ac"); // cursor 10, step 4, up
        assert_eq!(c.cut(3, false), 3);
        assert!(!c.first_entry && c.first_reply);
        assert_eq!(c.cursor, 14);
        // The next angle-0 entry is not forced: TABLE[14] = 2 ... and the
        // one after, TABLE[18] = 1, shows the table, not the flag, decides.
        assert_eq!(c.cut(0, false), 2);
        assert_eq!(c.cut(0, false), 1);
        assert_eq!(c.cut(6, true), 6);
        assert!(!c.first_reply);
    }

    #[test]
    fn pullbacks_read_metres_as_millimetres() {
        assert_eq!(pullback_mm("0.5"), Some(500));
        assert_eq!(pullback_mm(" 1.25 "), Some(1250));
        assert_eq!(pullback_mm("0.0"), None);
        assert_eq!(pullback_mm("junk"), None);
        assert_eq!(pullback_mm("nan"), None);
        assert_eq!(pullback_mm(""), None);
        assert_eq!(dialog_animation_row(10_030), Some(30));
        assert_eq!(dialog_animation_row(9_999), None);
    }
}
