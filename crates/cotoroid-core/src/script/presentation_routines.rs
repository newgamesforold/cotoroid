// SPDX-License-Identifier: GPL-3.0-or-later

//! The presentation routines (ADR-0029, `specs/presentation.md`): fades, the
//! area's flags, the camera, music, ambient sound, sound objects, rumble,
//! movies, video effects, lightsabers, barks and `CutsceneAttack`. Bound by
//! name and signature with the core's other world routines (registered from
//! `routines.rs`). The state and its timing are in
//! [`crate::presentation`]; these handlers only read arguments.
//!
//! Nothing here names a module, tag or resref of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue, ObjectId};
use cotoroid_protocol::{
    AmbientCue, EntityId, EntityKind, FadeDirection, MusicCue, ScriptObject, SoundCue,
};

use super::objects;
use super::scheduler::{delay_ticks, script_degrees_to_facing};
use crate::presentation::colour_permille;
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Float as F, Int as I, Object as O, String as S, Vector as V, Void};

/// `(name, return type, parameter types, handler)` of every presentation
/// routine (K1 `nwscript.nss` signatures).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    // the fade
    (
        "SetGlobalFadeOut",
        Void,
        &[F, F, F, F, F],
        set_global_fade_out,
    ),
    (
        "SetGlobalFadeIn",
        Void,
        &[F, F, F, F, F],
        set_global_fade_in,
    ),
    ("HoldWorldFadeInForDialog", Void, &[], hold_world_fade_in),
    // the area
    ("SetAreaUnescapable", Void, &[I], set_area_unescapable),
    ("GetAreaUnescapable", I, &[], get_area_unescapable),
    ("SetReturnStrref", Void, &[I, I, I], set_return_strref),
    // the camera
    ("SetCameraFacing", Void, &[F], set_camera_facing),
    ("SetCameraMode", Void, &[O, I], set_camera_mode),
    // music
    ("MusicBackgroundPlay", Void, &[O], music_background_play),
    ("MusicBackgroundStop", Void, &[O], music_background_stop),
    (
        "MusicBackgroundSetDelay",
        Void,
        &[O, I],
        music_background_set_delay,
    ),
    (
        "MusicBackgroundChangeDay",
        Void,
        &[O, I],
        music_background_change_day,
    ),
    (
        "MusicBackgroundChangeNight",
        Void,
        &[O, I],
        music_background_change_night,
    ),
    ("MusicBattlePlay", Void, &[O], music_battle_play),
    ("MusicBattleStop", Void, &[O], music_battle_stop),
    ("MusicBattleChange", Void, &[O, I], music_battle_change),
    ("SetMusicVolume", Void, &[F], set_music_volume),
    // ambient sound
    ("AmbientSoundPlay", Void, &[O], ambient_sound_play),
    ("AmbientSoundStop", Void, &[O], ambient_sound_stop),
    (
        "AmbientSoundChangeDay",
        Void,
        &[O, I],
        ambient_sound_change_day,
    ),
    (
        "AmbientSoundChangeNight",
        Void,
        &[O, I],
        ambient_sound_change_night,
    ),
    (
        "AmbientSoundSetDayVolume",
        Void,
        &[O, I],
        ambient_sound_set_day_volume,
    ),
    (
        "AmbientSoundSetNightVolume",
        Void,
        &[O, I],
        ambient_sound_set_night_volume,
    ),
    // sound objects and one-shot sounds
    ("SoundObjectPlay", Void, &[O], sound_object_play),
    ("SoundObjectStop", Void, &[O], sound_object_stop),
    (
        "SoundObjectSetVolume",
        Void,
        &[O, I],
        sound_object_set_volume,
    ),
    (
        "SoundObjectFadeAndStop",
        Void,
        &[O, F],
        sound_object_fade_and_stop,
    ),
    (
        "SoundObjectSetPosition",
        Void,
        &[O, V],
        sound_object_set_position,
    ),
    ("PlaySound", Void, &[S], play_sound),
    ("PlayRumblePattern", I, &[I], play_rumble_pattern),
    ("StopRumblePattern", I, &[I], stop_rumble_pattern),
    // movies
    ("PlayMovie", Void, &[S], play_movie),
    ("QueueMovie", Void, &[S, I], queue_movie),
    ("PlayMovieQueue", Void, &[I], play_movie_queue),
    ("IsMoviePlaying", I, &[], is_movie_playing),
    // effects on the picture and the interface
    ("EnableVideoEffect", Void, &[I], enable_video_effect),
    ("DisableVideoEffect", Void, &[], disable_video_effect),
    ("ShowTutorialWindow", Void, &[I], show_tutorial_window),
    ("BarkString", Void, &[O, I], bark_string),
    (
        "SetLightsaberPowered",
        Void,
        &[O, I, I, I],
        set_lightsaber_powered,
    ),
    // the scripted attack
    ("CutsceneAttack", Void, &[O, I, I, I], cutscene_attack),
];

// ---- argument helpers ---------------------------------------------------------

fn int(c: &ActionCall<'_>, i: usize) -> i32 {
    match c.args.get(i) {
        Some(HostValue::Int(v)) => *v,
        _ => 0,
    }
}

fn float(c: &ActionCall<'_>, i: usize) -> f32 {
    match c.args.get(i) {
        Some(HostValue::Float(v)) => *v,
        _ => 0.0,
    }
}

fn text(c: &ActionCall<'_>, i: usize) -> String {
    match c.args.get(i) {
        Some(HostValue::String(s)) => String::from_utf8_lossy(s.as_bytes()).trim().to_owned(),
        _ => String::new(),
    }
}

fn object_id(c: &ActionCall<'_>, i: usize) -> ObjectId {
    match c.args.get(i) {
        Some(HostValue::Object(o)) => *o,
        _ => ObjectId::INVALID,
    }
}

/// The live entity an object argument names.
fn entity(w: &World, id: ObjectId) -> Option<EntityId> {
    match objects::decode(id) {
        Some(ScriptObject::Entity(e)) if w.contains(e) => Some(e),
        _ => None,
    }
}

/// Whether an object argument names the area (the music and ambient-sound
/// routines take the area; KotOR.js ignores anything else).
fn is_area(id: ObjectId) -> bool {
    matches!(objects::decode(id), Some(ScriptObject::Area))
}

/// Seconds to ticks, as `DelayCommand` does it.
fn ticks(seconds: f32) -> u64 {
    delay_ticks(seconds)
}

fn done() -> R {
    Ok(HostValue::Void)
}

// ---- the fade -------------------------------------------------------------------

fn fade(w: &mut World, c: &ActionCall<'_>, direction: FadeDirection) -> R {
    let colour = [
        colour_permille(float(c, 2)),
        colour_permille(float(c, 3)),
        colour_permille(float(c, 4)),
    ];
    w.set_global_fade(direction, ticks(float(c, 0)), ticks(float(c, 1)), colour);
    done()
}

/// `SetGlobalFadeOut(fWait, fLength, fR, fG, fB)`.
fn set_global_fade_out(w: &mut World, c: ActionCall<'_>) -> R {
    fade(w, &c, FadeDirection::Out)
}

/// `SetGlobalFadeIn(fWait, fLength, fR, fG, fB)`.
fn set_global_fade_in(w: &mut World, c: ActionCall<'_>) -> R {
    fade(w, &c, FadeDirection::In)
}

/// `HoldWorldFadeInForDialog()`.
fn hold_world_fade_in(w: &mut World, _c: ActionCall<'_>) -> R {
    w.hold_world_fade_in();
    done()
}

// ---- the area -------------------------------------------------------------------

/// `SetAreaUnescapable(bUnescapable)`.
fn set_area_unescapable(w: &mut World, c: ActionCall<'_>) -> R {
    w.set_area_unescapable(int(&c, 0) != 0);
    done()
}

/// `GetAreaUnescapable()`.
fn get_area_unescapable(w: &mut World, _c: ActionCall<'_>) -> R {
    Ok(HostValue::Int(i32::from(w.area_unescapable())))
}

/// `SetReturnStrref(bShow, srStringRef, srReturnQueryStrRef)`.
fn set_return_strref(w: &mut World, c: ActionCall<'_>) -> R {
    w.set_return_button(int(&c, 0) != 0, int(&c, 1), int(&c, 2));
    done()
}

// ---- the camera -----------------------------------------------------------------

/// `SetCameraFacing(fDirection)`: degrees counter-clockwise from east, as
/// `SetFacing`; a non-finite value is ignored.
fn set_camera_facing(w: &mut World, c: ActionCall<'_>) -> R {
    match script_degrees_to_facing(float(&c, 0)) {
        Some(facing) => w.set_camera_facing(facing),
        None => w
            .presentation
            .stats
            .bump("ignored_camera_facing_not_finite"),
    }
    done()
}

/// `SetCameraMode(oPlayer, nCameraMode)`.
fn set_camera_mode(w: &mut World, c: ActionCall<'_>) -> R {
    match entity(w, object_id(&c, 0)) {
        Some(who) => {
            w.set_camera_mode(who, int(&c, 1));
        }
        None => w.presentation.stats.bump("ignored_camera_mode_no_object"),
    }
    done()
}

// ---- music and ambient sound ----------------------------------------------------

fn music(w: &mut World, c: &ActionCall<'_>, cue: impl FnOnce(&ActionCall<'_>) -> MusicCue) -> R {
    if is_area(object_id(c, 0)) {
        let cue = cue(c);
        w.music_cue(cue);
    } else {
        w.presentation.stats.bump("ignored_music_not_area");
    }
    done()
}

fn music_background_play(w: &mut World, c: ActionCall<'_>) -> R {
    music(w, &c, |_| MusicCue::BackgroundPlay)
}

fn music_background_stop(w: &mut World, c: ActionCall<'_>) -> R {
    music(w, &c, |_| MusicCue::BackgroundStop)
}

fn music_background_set_delay(w: &mut World, c: ActionCall<'_>) -> R {
    music(w, &c, |c| MusicCue::BackgroundDelay(int(c, 1)))
}

// KotOR II appends `nStreamingMusic` (argument 2) to both
// `MusicBackgroundChange*`. No script sets it, so it is ignored (ADR-0012
// amendment 33).
fn music_background_change_day(w: &mut World, c: ActionCall<'_>) -> R {
    music(w, &c, |c| MusicCue::BackgroundDay(int(c, 1)))
}

fn music_background_change_night(w: &mut World, c: ActionCall<'_>) -> R {
    music(w, &c, |c| MusicCue::BackgroundNight(int(c, 1)))
}

fn music_battle_play(w: &mut World, c: ActionCall<'_>) -> R {
    music(w, &c, |_| MusicCue::BattlePlay)
}

fn music_battle_stop(w: &mut World, c: ActionCall<'_>) -> R {
    music(w, &c, |_| MusicCue::BattleStop)
}

fn music_battle_change(w: &mut World, c: ActionCall<'_>) -> R {
    music(w, &c, |c| MusicCue::BattleTrack(int(c, 1)))
}

/// `SetMusicVolume(fVolume)`: a fraction, in thousandths.
fn set_music_volume(w: &mut World, c: ActionCall<'_>) -> R {
    w.music_cue(MusicCue::Volume(colour_permille(float(&c, 0))));
    done()
}

fn ambient(
    w: &mut World,
    c: &ActionCall<'_>,
    cue: impl FnOnce(&ActionCall<'_>) -> AmbientCue,
) -> R {
    if is_area(object_id(c, 0)) {
        let cue = cue(c);
        w.ambient_cue(cue);
    } else {
        w.presentation.stats.bump("ignored_ambient_not_area");
    }
    done()
}

fn ambient_sound_play(w: &mut World, c: ActionCall<'_>) -> R {
    ambient(w, &c, |_| AmbientCue::Play)
}

fn ambient_sound_stop(w: &mut World, c: ActionCall<'_>) -> R {
    ambient(w, &c, |_| AmbientCue::Stop)
}

fn ambient_sound_change_day(w: &mut World, c: ActionCall<'_>) -> R {
    ambient(w, &c, |c| AmbientCue::DayTrack(int(c, 1)))
}

fn ambient_sound_change_night(w: &mut World, c: ActionCall<'_>) -> R {
    ambient(w, &c, |c| AmbientCue::NightTrack(int(c, 1)))
}

fn ambient_sound_set_day_volume(w: &mut World, c: ActionCall<'_>) -> R {
    ambient(w, &c, |c| AmbientCue::DayVolume(int(c, 1)))
}

fn ambient_sound_set_night_volume(w: &mut World, c: ActionCall<'_>) -> R {
    ambient(w, &c, |c| AmbientCue::NightVolume(int(c, 1)))
}

// ---- sound objects --------------------------------------------------------------

fn sound(w: &mut World, c: &ActionCall<'_>, cue: SoundCue) -> R {
    match entity(w, object_id(c, 0)).filter(|e| w.is_sound_object(*e)) {
        Some(e) => w.sound_cue(e, cue),
        None => w
            .presentation
            .stats
            .bump("ignored_sound_not_a_sound_object"),
    }
    done()
}

fn sound_object_play(w: &mut World, c: ActionCall<'_>) -> R {
    sound(w, &c, SoundCue::Play)
}

fn sound_object_stop(w: &mut World, c: ActionCall<'_>) -> R {
    sound(w, &c, SoundCue::Stop)
}

fn sound_object_set_volume(w: &mut World, c: ActionCall<'_>) -> R {
    let volume = int(&c, 1);
    sound(w, &c, SoundCue::Volume(volume))
}

/// `SoundObjectSetFixedVariance(object, M)`: the engine sound's playback rate.
pub(super) fn sound_object_set_fixed_variance(w: &mut World, c: &ActionCall<'_>) -> R {
    let rate_milli = crate::presentation::playback_rate_milli(float(c, 1));
    sound(w, c, SoundCue::PlaybackRate { rate_milli })
}

fn sound_object_fade_and_stop(w: &mut World, c: ActionCall<'_>) -> R {
    let ticks = ticks(float(&c, 1));
    sound(w, &c, SoundCue::FadeAndStop { ticks })
}

/// `SoundObjectSetPosition(oSound, vPosition)`: the sound object stands at the
/// point from now on ([`World::set_sound_position`]). A component that is not
/// finite is ignored (counted).
fn sound_object_set_position(w: &mut World, c: ActionCall<'_>) -> R {
    let to = match c.args.get(1) {
        Some(HostValue::Vector(v)) if v.x.is_finite() && v.y.is_finite() && v.z.is_finite() => {
            super::routines::quantise(*v)
        }
        _ => {
            w.presentation
                .stats
                .bump("ignored_sound_position_not_finite");
            return done();
        }
    };
    match entity(w, object_id(&c, 0)).filter(|e| w.is_sound_object(*e)) {
        Some(e) => w.set_sound_position(e, to),
        None => w
            .presentation
            .stats
            .bump("ignored_sound_not_a_sound_object"),
    }
    done()
}

/// `PlaySound(sSoundName)`: play a named cue at the calling entity.
fn play_sound(w: &mut World, c: ActionCall<'_>) -> R {
    let Some(ScriptObject::Entity(caller)) = objects::decode(c.context.caller) else {
        w.presentation
            .stats
            .bump("ignored_named_sound_nonspatial_caller");
        return done();
    };
    if !w.contains(caller) {
        w.presentation
            .stats
            .bump("ignored_named_sound_invalid_caller");
        return done();
    }
    w.play_sound_named(caller, &text(&c, 0));
    done()
}

/// `PlayRumblePattern(nPattern)`: always TRUE (KotOR.js).
fn play_rumble_pattern(w: &mut World, c: ActionCall<'_>) -> R {
    w.rumble(int(&c, 0), true);
    Ok(HostValue::Int(1))
}

/// `StopRumblePattern(nPattern)`: always TRUE (KotOR.js).
fn stop_rumble_pattern(w: &mut World, c: ActionCall<'_>) -> R {
    w.rumble(int(&c, 0), false);
    Ok(HostValue::Int(1))
}

// ---- movies and effects ---------------------------------------------------------

/// `PlayMovie(sMovie)`.
fn play_movie(w: &mut World, c: ActionCall<'_>) -> R {
    w.play_movie(&text(&c, 0));
    done()
}

// KotOR II's `PlayMovie` appends `nStreamingMusic` (argument 1): the area's
// music goes on under the film. Ignored (ADR-0012 amendment 33).
/// `QueueMovie(sMovie, bSkippable)`.
fn queue_movie(w: &mut World, c: ActionCall<'_>) -> R {
    w.queue_movie(&text(&c, 0), int(&c, 1) != 0);
    done()
}

/// `PlayMovieQueue(bAllowSkips)`.
fn play_movie_queue(w: &mut World, c: ActionCall<'_>) -> R {
    w.play_movie_queue(int(&c, 0) != 0);
    done()
}

/// `IsMoviePlaying()`: the core plays nothing, so a movie is never playing.
fn is_movie_playing(w: &mut World, _c: ActionCall<'_>) -> R {
    w.presentation.stats.bump("is_movie_playing");
    Ok(HostValue::Int(0))
}

/// `EnableVideoEffect(nEffectType)`.
fn enable_video_effect(w: &mut World, c: ActionCall<'_>) -> R {
    w.set_video_effect(Some(int(&c, 0)));
    done()
}

/// `DisableVideoEffect()`.
fn disable_video_effect(w: &mut World, _c: ActionCall<'_>) -> R {
    w.set_video_effect(None);
    done()
}

/// `ShowTutorialWindow(nWindow)`.
fn show_tutorial_window(w: &mut World, c: ActionCall<'_>) -> R {
    w.show_tutorial_window(int(&c, 0));
    done()
}

/// `BarkString(oCreature, strRef)`; KotOR II appends `nBarkX` and `nBarkY`.
// The bark box position (arguments 2 and 3) is ignored: it is a
// place on the original's 800 by 600 screen (ADR-0012 amendment 33).
fn bark_string(w: &mut World, c: ActionCall<'_>) -> R {
    match entity(w, object_id(&c, 0)) {
        Some(e) => w.bark_string(e, int(&c, 1)),
        None => w.presentation.stats.bump("ignored_bark_no_object"),
    }
    done()
}

/// `SetLightsaberPowered(oCreature, bOverride, bPowered, bShowTransition)`.
fn set_lightsaber_powered(w: &mut World, c: ActionCall<'_>) -> R {
    let creature = entity(w, object_id(&c, 0)).filter(|e| {
        w.entities
            .get(e)
            .map(|x| x.kind)
            .is_some_and(|k| matches!(k, EntityKind::Creature | EntityKind::Player))
    });
    match creature {
        Some(e) => w.set_lightsaber(e, int(&c, 1) != 0, int(&c, 2) != 0, int(&c, 3) != 0),
        None => w
            .presentation
            .stats
            .bump("ignored_lightsaber_not_a_creature"),
    }
    done()
}

// ---- the scripted attack --------------------------------------------------------

/// `CutsceneAttack(oTarget, nAnimation, nAttackResult, nDamage)` by
/// `OBJECT_SELF`.
fn cutscene_attack(w: &mut World, c: ActionCall<'_>) -> R {
    let attacker = entity(w, c.context.caller);
    let target = entity(w, object_id(&c, 0));
    match (attacker, target) {
        (Some(a), Some(t)) => {
            w.cutscene_attack(a, t, int(&c, 1), int(&c, 2), int(&c, 3));
        }
        _ => w.presentation.stats.bump("ignored_cutscene_attack_object"),
    }
    done()
}
