// SPDX-License-Identifier: GPL-3.0-or-later

//! Presentation state (ADR-0029, `specs/presentation.md`): what scripts set
//! for the player to see and hear, which gameplay may read and a frontend
//! draws.
//!
//! The core owns the state and every timing in it:
//!
//! * **The global fade** (`SetGlobalFadeOut`, `SetGlobalFadeIn`) is a start
//!   tick, an end tick, two opacities and a colour. The opacity at a tick is
//!   an integer interpolation ([`FadeState::alpha_at`]); the snapshot carries
//!   it, so a frontend draws a rectangle and never times anything.
//! * **Area flags** (`SetAreaUnescapable`, the area's `Unescapable` field,
//!   `SetReturnStrref`) are plain state that other systems may read
//!   ([`World::area_unescapable`]).
//! * **The camera** (`SetCameraFacing`, `SetCameraMode`) is an order the
//!   frontend applies when its serial changes.
//! * **Sound** (music, ambient sound, sound objects, rumble, movies) is a
//!   set of switches and cues: the core records what scripts asked for and
//!   reports it as events; it plays nothing and times nothing a rule needs.
//! * **A cutscene's scripted attack** (`CutsceneAttack`) is the one routine
//!   here that changes the simulation: the animation starts, and a hit
//!   deals the script's damage at a tick the core decides.
//!
//! Nothing here names a module, area, tag or resref of the game, reads a
//! clock, iterates a hash container or draws a random number.

use std::collections::{BTreeMap, BTreeSet};

use cotoroid_protocol::{
    AmbientCue, AmbientView, CameraView, CoreEvent, DamageCause, EntityId, EntityKind, Facing,
    FadeDirection, FadePhase, FadeView, ItemId, LightsaberView, MapRevealView, MapView, MusicCue,
    MusicView, PresentationChange, PresentationView, ReturnButtonView, RoomAnimationView, SoundCue,
    SoundObjectView, SoundSwitch, Tick,
};
use serde::{Deserialize, Serialize};

use crate::angle::facing_from_direction;
use crate::combat::{DEFAULT_HIT_TICK, Hostility, ReactionOrigin, hostility};
use crate::script::animation::scaled_ticks;
use crate::script::delay_ticks_of as delay_ticks;
use crate::world::World;

/// (ADR-0062) What caused a script visual or beam: the power whose impact
/// script applied it (a `spells.2da` row) and the applying object. Both are
/// `None` from a script that is not an impact script, and from no object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct VisualCause {
    pub spell: Option<i32>,
    pub creator: Option<EntityId>,
}

/// The most map reveals the state keeps (ADR-0012 amendment 5).
pub const MAP_REVEALS: usize = 256;

/// A fully covered screen, in thousandths.
pub const FULL: u16 = 1000;

/// The most movies a queue holds (a script that queues more is ignored).
pub const MAX_MOVIE_QUEUE: usize = 64;

/// The most scripted hits waiting at once (a cutscene has a handful).
pub const MAX_PENDING_HITS: usize = 256;

/// **Provisional** length of the fade in the core starts when a module is
/// entered with the screen covered (the engine fades a module in by itself;
/// `HoldWorldFadeInForDialog` does nothing in K1): 1 s.
pub const ENTRY_FADE_IN_TICKS: u64 = 60;

/// **Provisional:** how long a screen a line's fade out covered stays
/// covered once its conversation has ended, then how long it takes to clear.
const LINE_FADE_HOLD_TICKS: u64 = 120;
const LINE_FADE_CLEAR_TICKS: u64 = 30;

/// The time a conversation line's fade has already counted when it starts:
/// 0.1 s, so its hold is the `FadeDelay` less 0.1 s
/// (unverified per frame).
const LINE_FADE_CLOCK_START: f32 = 0.1;

/// The global screen fade (decision 1 of ADR-0029).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FadeState {
    /// The direction of the call.
    pub direction: FadeDirection,
    /// The fade colour in thousandths.
    pub colour: [u16; 3],
    /// The tick the call was made.
    pub called: u64,
    /// The tick the opacity starts to change (`called` plus the wait).
    pub start: u64,
    /// The tick the opacity has finished changing (`start` plus the length).
    pub end: u64,
    /// The opacity before `start`, in thousandths.
    pub from: u16,
    /// The opacity from `end` on, in thousandths.
    pub to: u16,
    /// A conversation line asked for it, not a script (ADR-0029 amendment 5).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub line: bool,
}

impl FadeState {
    /// The opacity at `tick`, in thousandths: `from` before `start`, `to` from
    /// `end` on, and between them the linear interpolation in integers
    /// (`from + (to - from) * (tick - start) / (end - start)`, the division
    /// truncating towards zero). A frontend may ease it; the core does not.
    #[must_use]
    pub fn alpha_at(&self, tick: u64) -> u16 {
        if tick < self.start {
            return self.from;
        }
        if tick >= self.end {
            return self.to;
        }
        let span = i64::try_from(self.end - self.start).unwrap_or(i64::MAX);
        let done = i64::try_from(tick - self.start).unwrap_or(i64::MAX);
        let delta = i64::from(self.to) - i64::from(self.from);
        let value = i64::from(self.from) + i128_div(delta, done, span);
        u16::try_from(value.clamp(0, i64::from(FULL))).unwrap_or(FULL)
    }

    /// Where the fade stands at `tick`.
    #[must_use]
    pub fn phase_at(&self, tick: u64) -> FadePhase {
        if tick < self.start {
            FadePhase::Waiting
        } else if tick < self.end {
            FadePhase::Ramping
        } else if self.direction == FadeDirection::Out {
            FadePhase::Held
        } else {
            FadePhase::Clear
        }
    }

    /// Whether a fade in has finished (nothing is left to draw).
    #[must_use]
    pub fn is_settled_clear(&self, tick: u64) -> bool {
        self.direction == FadeDirection::In && tick >= self.end
    }
}

/// `a * b / c` in 128 bits, truncating towards zero (`c` is positive).
fn i128_div(a: i64, b: i64, c: i64) -> i64 {
    let v = i128::from(a) * i128::from(b) / i128::from(c.max(1));
    i64::try_from(v).unwrap_or(0)
}

/// A sound object a script switched.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoundObjectState {
    /// Started and not stopped.
    pub playing: bool,
    /// The volume a script set.
    pub volume: Option<i32>,
}

/// A lightsaber state a script set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LightsaberState {
    /// The script's override replaces the game's state.
    pub overridden: bool,
    /// The power state asked for.
    pub powered: bool,
}

/// A hit of a scripted attack, waiting for its tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptedHit {
    /// The tick the damage lands.
    pub due: u64,
    /// The attacker.
    pub attacker: EntityId,
    /// The target.
    pub target: EntityId,
    /// The damage.
    pub damage: i32,
}

/// What `CutsceneAttack`'s animation row plays.
struct CutsceneClip {
    /// The clip of the `AnimationStarted` event and its length in ticks
    /// (`None`: the row names no clip the attacker's model can play).
    event: Option<(String, u64)>,
    /// The clip the defender's reaction follows (`None`: none, or the model
    /// fell back to its terminal `default`).
    attack_clip: Option<String>,
    /// Ticks from the call to the hit.
    hit_offset: u64,
}

/// The presentation state of a module world (the fade is carried across a
/// module change, the rest is the module's own; ADR-0029 decision 9).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresentationState {
    /// The last fade asked for (`None`: never, or a fade in that finished).
    pub fade: Option<FadeState>,
    /// The area is unescapable.
    pub unescapable: bool,
    /// The map's return button, when a script set it.
    pub return_button: Option<ReturnButtonView>,
    /// The camera.
    pub camera: CameraView,
    /// The music.
    pub music: MusicView,
    /// The ambient sound.
    pub ambient: AmbientView,
    /// The sound objects a script switched.
    pub sounds: BTreeMap<EntityId, SoundObjectState>,
    /// The lightsabers a script switched.
    pub lightsabers: BTreeMap<EntityId, LightsaberState>,
    /// The enabled video effect.
    pub video_effect: Option<i32>,
    /// The movies queued by `QueueMovie`, with their skippable flags.
    pub movie_queue: Vec<(String, bool)>,
    /// Scripted hits waiting for their tick, in the order they were made.
    pub hits: Vec<ScriptedHit>,
    /// The tick a module was entered with the screen covered and the entry
    /// fade-in has not started (ADR-0029 decision 2).
    pub entry_fade_from: Option<u64>,
    /// What `RevealMap` revealed of the area map (ADR-0012 amendment 5).
    #[serde(default)]
    pub map: MapView,
    /// (v39) The script loop each room plays (`PlayRoomAnimation`): the last
    /// animation asked for per room (lowercase model name), 1 to 20. Saved.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub room_animations: BTreeMap<String, i32>,
    /// (v39, ADR-0029 amendment 6) The tutorial windows (`ShowTutorialWindow`
    /// arguments) already shown: a window pops up once, so a second call does
    /// nothing (the routine's own text in `nwscript.nss`). Saved, and carried
    /// across a module change as the party's record is. The original
    /// save's bit field is read and not used.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub tutorial_shown: BTreeSet<i32>,
    /// When `PlayMovie` was last asked for: a conversation a script starts
    /// waits a moment after it ([`World::film_holds_conversations`]). Not
    /// saved: it matters for half a second, under the film.
    #[serde(skip)]
    pub film_at: Option<Tick>,
    /// Counters (tooling; not hashed, not saved).
    #[serde(skip)]
    pub stats: PresentationStats,
}

/// Presentation counters (tooling; not part of the determinism hash).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PresentationStats {
    /// Counts by name, sorted: `fade_out`, `fade_in`, `fade_waited`,
    /// `unescapable_set`, `camera_facing`, `camera_mode`, `music_*`,
    /// `ambient_*`, `sound_*`, `rumble`, `movie`, `lightsaber`, `bark`,
    /// `cutscene_attack`, `cutscene_hit`, ... and the `ignored_*` family: calls
    /// that named the wrong kind of object or a value out of range.
    pub counts: BTreeMap<String, u64>,
    /// The longest fade length asked for, in ticks.
    pub longest_fade_ticks: u64,
    /// The first fade out and the first fade in, as `(tick, wait, length)`.
    pub first_fade_out: Option<(u64, u64, u64)>,
    /// See [`Self::first_fade_out`].
    pub first_fade_in: Option<(u64, u64, u64)>,
    /// Every `PlayRoomAnimation` animation per room (lowercase
    /// model name), including out-of-range ones the state refuses. Tooling;
    /// the state is [`PresentationState::room_animations`].
    pub room_animations: BTreeMap<String, i32>,
}

impl PresentationStats {
    pub(crate) fn bump(&mut self, key: &str) {
        *self.counts.entry(key.to_owned()).or_insert(0) += 1;
    }

    /// A count by name (0 when never counted).
    #[must_use]
    pub fn count(&self, key: &str) -> u64 {
        self.counts.get(key).copied().unwrap_or(0)
    }
}

impl PresentationState {
    /// The opacity of the screen fade at `tick`, in thousandths.
    #[must_use]
    pub fn fade_alpha(&self, tick: u64) -> u16 {
        self.fade.map_or(0, |f| f.alpha_at(tick))
    }

    /// Whether a fade is still holding or changing at `tick` (it has not
    /// reached its end opacity).
    #[must_use]
    pub fn fade_running(&self, tick: u64) -> bool {
        self.fade.is_some_and(|f| tick < f.end)
    }

    /// The wire view at `tick`.
    #[must_use]
    pub fn view(&self, tick: u64) -> PresentationView {
        let fade = match self.fade {
            None => FadeView::default(),
            Some(f) => FadeView {
                phase: f.phase_at(tick),
                direction: f.direction,
                colour: f.colour,
                alpha_permille: f.alpha_at(tick),
                start: Tick(f.start),
                end: Tick(f.end),
            },
        };
        PresentationView {
            fade,
            unescapable: self.unescapable,
            return_button: self.return_button,
            camera: self.camera,
            music: self.music,
            ambient: self.ambient,
            sounds: self
                .sounds
                .iter()
                .map(|(entity, s)| SoundObjectView {
                    entity: *entity,
                    playing: s.playing,
                    volume: s.volume,
                })
                .collect(),
            lightsabers: self
                .lightsabers
                .iter()
                .map(|(entity, l)| LightsaberView {
                    entity: *entity,
                    overridden: l.overridden,
                    powered: l.powered,
                })
                .collect(),
            video_effect: self.video_effect,
            map: self.map.clone(),
            room_animations: self
                .room_animations
                .iter()
                .map(|(room, animation)| RoomAnimationView {
                    room: room.clone(),
                    animation: *animation,
                })
                .collect(),
            kept_visuals: Vec::new(),
            effect_icons: Vec::new(),
            hidden: Vec::new(),
        }
    }
}

/// A script's colour component (0 to 1, normalised) as thousandths, half to
/// even, clamped (a NaN is 0).
#[must_use]
pub fn colour_permille(value: f32) -> u16 {
    if value.is_nan() {
        return 0;
    }
    let v = crate::geometry::round_half_even_saturating(f64::from(value) * 1000.0)
        .clamp(0, i64::from(FULL));
    u16::try_from(v).unwrap_or(0)
}

/// Carries the fade from the module being left into the new world (the
/// screen is the player's, not the module's; ADR-0029 decision 9). The
/// clock is shared, so the ticks mean the same in both worlds.
pub(crate) fn carry_over(new: &mut World, old: &World) {
    new.presentation.fade = old.presentation.fade;
    new.presentation
        .tutorial_shown
        .clone_from(&old.presentation.tutorial_shown);
    new.presentation.stats = old.presentation.stats.clone();
    // The engine fades a module in by itself: a screen that is covered (or
    // going to be) when the module is entered is faded in from the next
    // tick on, unless a script of the new module asks for a fade of its own
    // or holds the fade-in for a conversation (decision 2).
    // A fade out still waiting counts: `SetGlobalFadeOut(1.0, 0.5)` then
    // `StartNewModule` in one script (the Manaan taxi mod does this, with a
    // `DelayCommand` fade in that dies with the module left) covers the new
    // module a second after arrival with nothing to lift it.
    let now = new.tick.0;
    if old
        .presentation
        .fade
        .is_some_and(|f| f.direction == FadeDirection::Out)
    {
        new.presentation.entry_fade_from = Some(now);
    }
}

impl World {
    /// A module entered again in place (`StartNewModule` of the current one)
    /// fades in like any other when the screen is covered (ADR-0029 amendment
    /// 23). A fade out still waiting is left to the delayed commands of the
    /// script, which outlive the re-entry.
    pub(crate) fn fade_in_covered_arrival(&mut self) {
        let now = self.tick.0;
        if self
            .presentation
            .fade
            .is_some_and(|f| f.direction == FadeDirection::Out && f.alpha_at(now) > 0)
        {
            self.presentation.entry_fade_from = Some(now);
        }
    }

    /// The presentation state.
    #[must_use]
    pub fn presentation(&self) -> &PresentationState {
        &self.presentation
    }

    /// The presentation counters.
    #[must_use]
    pub fn presentation_stats(&self) -> &PresentationStats {
        &self.presentation.stats
    }

    /// The wire view of the presentation state at the current tick.
    #[must_use]
    pub fn presentation_view(&self) -> PresentationView {
        let mut view = self.presentation.view(self.tick.0);
        view.kept_visuals = self.kept_visual_views();
        view.effect_icons = self.effect_icon_views();
        view.hidden = self
            .entities
            .iter()
            .filter(|(_, e)| e.hidden)
            .map(|(id, _)| *id)
            .collect();
        view.music.battle_music_active = match self.presentation.music.battle {
            SoundSwitch::Playing => true,
            SoundSwitch::Stopped => false,
            SoundSwitch::Default => self.auto_battle_music_active(),
            _ => self.auto_battle_music_active(),
        };
        view
    }

    /// Battle music follows hostile combat involving a party member unless a
    /// script explicitly starts or stops it. The combat grace period is the
    /// same `in_combat` state exposed to scripts and snapshots.
    fn auto_battle_music_active(&self) -> bool {
        self.control.party().iter().any(|party_member| {
            self.in_combat(*party_member)
                && self.entities.keys().any(|opponent| {
                    opponent != party_member
                        && self.in_combat(*opponent)
                        && self.has_combat_link(*party_member, *opponent)
                        && (hostility(self, *party_member, *opponent) == Hostility::Hostile
                            || hostility(self, *opponent, *party_member) == Hostility::Hostile)
                })
        })
    }

    fn has_combat_link(&self, a: EntityId, b: EntityId) -> bool {
        self.attempted_attack_target(a) == Some(b)
            || self.attempted_attack_target(b) == Some(a)
            || self
                .combatant(a)
                .is_some_and(|c| c.last_target == Some(b) || c.last_hostile_actor == Some(b))
            || self
                .combatant(b)
                .is_some_and(|c| c.last_target == Some(a) || c.last_hostile_actor == Some(a))
    }

    /// Whether the area is unescapable (`GetAreaUnescapable`). The party and
    /// map screens read it; nothing in the core refuses a transition because
    /// of it (ADR-0029 decision 6).
    #[must_use]
    pub fn area_unescapable(&self) -> bool {
        self.presentation.unescapable
    }

    /// The opacity of the screen fade now, in thousandths.
    #[must_use]
    pub fn fade_alpha_permille(&self) -> u16 {
        self.presentation.fade_alpha(self.tick.0)
    }

    fn present(&mut self, change: PresentationChange) {
        let tick = self.tick();
        self.out.push(CoreEvent::Presentation { tick, change });
    }

    /// `RevealMap` (ADR-0012 amendment 5): the whole map (`position` is
    /// `None`) or a part. The state is [`MapView`]; at most [`MAP_REVEALS`]
    /// reveals are kept, the oldest dropped first and counted.
    pub(crate) fn reveal_map(
        &mut self,
        position: Option<cotoroid_protocol::Position>,
        radius: i32,
    ) {
        match position {
            None => self.presentation.map.all = true,
            Some(position) => {
                let map = &mut self.presentation.map;
                map.reveals.push(MapRevealView { position, radius });
                if map.reveals.len() > MAP_REVEALS {
                    map.reveals.remove(0);
                    map.dropped = map.dropped.saturating_add(1);
                }
            }
        }
        self.presentation.stats.bump("map_reveal");
        self.present(PresentationChange::MapReveal { position, radius });
    }

    /// `ApplyEffectAtLocation` with a visual effect (ADR-0012 amendment 5).
    pub(crate) fn visual_effect_at(
        &mut self,
        effect: i32,
        position: cotoroid_protocol::Position,
        permanent: bool,
        ticks: u64,
        cause: VisualCause,
    ) {
        self.presentation.stats.bump("visual_effect_at_location");
        self.present(PresentationChange::VisualEffectAtLocation {
            effect,
            position,
            permanent,
            ticks,
            spell: cause.spell,
            creator: cause.creator,
        });
    }

    /// (ADR-0062) The cause a visual or beam applied now carries: the power
    /// whose impact script is running (a Force power or an item's power), and
    /// the applying object.
    pub(crate) fn visual_cause(&self, creator: Option<cotoroid_protocol::EntityId>) -> VisualCause {
        VisualCause {
            spell: self.running_spell().map(|s| s.spell),
            creator,
        }
    }

    /// `ApplyEffectToObject` with a visual effect (protocol v27, ADR-0012
    /// amendment 6). `kept`: the id of the kept `EffectKind::Visual` effect
    /// the look belongs to (ADR-0026 amendment 14), `None` when the
    /// visual is only shown.
    pub(crate) fn visual_effect_on(
        &mut self,
        effect: i32,
        entity: cotoroid_protocol::EntityId,
        permanent: bool,
        ticks: u64,
        kept: Option<u64>,
        cause: VisualCause,
    ) {
        self.presentation.stats.bump("visual_effect_on_object");
        self.present(PresentationChange::VisualEffectOnObject {
            effect,
            entity,
            permanent,
            ticks,
            kept,
            spell: cause.spell,
            creator: cause.creator,
        });
    }

    /// `ApplyEffectToObject` with an `EffectBeam` leaf (ADR-0012 amendment
    /// 17): the beam is shown, not applied.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn beam_on(
        &mut self,
        effect: i32,
        source: cotoroid_protocol::EntityId,
        target: cotoroid_protocol::EntityId,
        body_part: i32,
        miss: bool,
        permanent: bool,
        ticks: u64,
        kept: Option<u64>,
        cause: VisualCause,
    ) {
        // A beam is drawn on a creature, a placeable or a door only (ADR-0026
        // amendment 50); on anything else it is counted and shown nowhere.
        if !self.entities.get(&target).is_some_and(|e| {
            matches!(
                e.kind,
                cotoroid_protocol::EntityKind::Creature
                    | cotoroid_protocol::EntityKind::Player
                    | cotoroid_protocol::EntityKind::Placeable
                    | cotoroid_protocol::EntityKind::Door
            )
        }) {
            self.presentation.stats.bump("beam_target_refused");
            return;
        }
        self.presentation.stats.bump("beam");
        self.present(PresentationChange::Beam {
            effect,
            source,
            target,
            body_part,
            miss,
            permanent,
            ticks,
            kept,
            spell: cause.spell,
            creator: cause.creator,
        });
    }

    /// `DestroyObject` without `bNoFade` (ADR-0012 amendment 17): the
    /// frontend fades a copy of the object out after `hold_ticks`.
    /// One that is not drawn (`EnableRendering`) has nothing to fade.
    pub(crate) fn fade_out(&mut self, entity: cotoroid_protocol::EntityId, hold_ticks: u64) {
        if self.entities.get(&entity).is_some_and(|e| e.hidden) {
            return;
        }
        self.presentation.stats.bump("fade_out");
        self.present(PresentationChange::FadeOut { entity, hold_ticks });
    }

    /// Reads the area's own flags at module load (the `Unescapable` field of
    /// the ARE; `None` when absent).
    pub(crate) fn init_area_presentation(&mut self, unescapable: bool) {
        self.presentation.unescapable = unescapable;
    }

    // ---- the fade ---------------------------------------------------------------

    /// `SetGlobalFadeOut`/`SetGlobalFadeIn`: replaces the fade (ADR-0029
    /// decision 1). A fade out starts from the opacity the screen has when
    /// the call is made and ends covered; a fade in starts covered and ends
    /// clear. Both stay at their first opacity for `wait_ticks`, then change
    /// over `length_ticks` (0: they jump).
    pub(crate) fn set_global_fade(
        &mut self,
        direction: FadeDirection,
        wait_ticks: u64,
        length_ticks: u64,
        colour: [u16; 3],
    ) {
        let current = self.presentation.fade_alpha(self.tick.0);
        self.begin_fade(direction, wait_ticks, length_ticks, colour, current);
    }

    /// [`Self::set_global_fade`] with the opacity a fade out starts from.
    fn begin_fade(
        &mut self,
        direction: FadeDirection,
        wait_ticks: u64,
        length_ticks: u64,
        colour: [u16; 3],
        out_from: u16,
    ) {
        let (from, to) = match direction {
            FadeDirection::Out => (out_from, FULL),
            FadeDirection::In => (FULL, 0),
        };
        // The engine's own fade-in of a module entered covered outlasts a fade
        // out asked for before it starts (ADR-0029 amendment 9): the original
        // has no way to keep the level-load fade (`HoldWorldFadeInForDialog`
        // does nothing in K1; the later `SetFadeUntilScript`
        // exists for exactly that). Without it the race's return (`k_ptar_postswoop`) stayed black for good.
        let keep_entry = self
            .presentation
            .entry_fade_from
            .filter(|_| direction == FadeDirection::Out);
        self.start_fade(direction, wait_ticks, length_ticks, colour, from, to);
        if keep_entry.is_some() {
            self.presentation.entry_fade_from = keep_entry;
            self.presentation.stats.bump("entry_fade_kept");
        }
    }

    /// A conversation has ended: a screen a line's fade out left covered
    /// clears, after [`LINE_FADE_HOLD_TICKS`] and over
    /// [`LINE_FADE_CLEAR_TICKS`] (provisional; ADR-0029 amendment 5).
    /// Many conversations end on such a line with nothing after them to bring
    /// the picture back. The wait leaves room for a script's own fade or a
    /// module change, either of which replaces this one.
    pub(crate) fn release_line_fade(&mut self) {
        let now = self.tick.0;
        let Some(f) = self.presentation.fade else {
            return;
        };
        if f.line && f.direction == FadeDirection::Out {
            self.start_fade(
                FadeDirection::In,
                LINE_FADE_HOLD_TICKS,
                LINE_FADE_CLEAR_TICKS,
                f.colour,
                f.alpha_at(now),
                0,
            );
            if let Some(f) = self.presentation.fade.as_mut() {
                f.line = true;
            }
        }
    }

    /// A new conversation opens: what an earlier one's line still leaves on
    /// the screen (the hold of [`Self::release_line_fade`]) goes at once, as
    /// its first entry resets the fade its lines share (ADR-0029 amendment
    /// 32). A script's fade stays.
    pub(crate) fn clear_ended_line_fade(&mut self) {
        let Some(f) = self.presentation.fade.filter(|f| f.line) else {
            return;
        };
        let from = f.alpha_at(self.tick.0);
        if from > 0 {
            self.start_fade(FadeDirection::In, 0, 0, f.colour, from, 0);
            self.presentation.stats.bump("line_fade_lifted");
        }
    }

    /// The screen fade a conversation line carries (`FadeType`, `FadeColor`,
    /// `FadeDelay`, `FadeLength` of its DLG node; ADR-0029 amendment 5). The
    /// types are 1 instant out, 2 instant in, 3 timed in, 4 timed out; any
    /// other value is no fade. A fade in covers the
    /// screen at once and a fade out clears it at once, whatever the screen
    /// showed; either holds there, then changes linearly over the length.
    /// The hold is the delay less 0.1 s, as the original's fade
    /// starts its clock at 0.1 s (unverified per frame).
    ///
    /// `lifts`: the node is an entry. An entry without a fade of its own, blank or
    /// not, clears at once a line's fade out still in force (ADR-0029 amendment 16;
    /// amendment 13 began it: the winning verdict
    /// of the Sunry trial follows a fade out with no fade in and stayed black to
    /// the end). A reply passes the fade on, and a script's fade is never
    /// lifted.
    pub(crate) fn node_fade(&mut self, node: &cotoroid_formats::dlg::DlgNode, lifts: bool) {
        let (direction, timed) = match node.fade_type {
            Some(1) => (FadeDirection::Out, false),
            Some(2) => (FadeDirection::In, false),
            Some(3) => (FadeDirection::In, true),
            Some(4) => (FadeDirection::Out, true),
            _ => {
                if lifts {
                    self.lift_line_fade();
                }
                return;
            }
        };
        let wait = delay_ticks(node.fade_delay.unwrap_or(0.0) - LINE_FADE_CLOCK_START);
        let length = if timed {
            delay_ticks(node.fade_length.unwrap_or(0.0))
        } else {
            0
        };
        let colour = node.fade_color.unwrap_or([0.0; 3]).map(colour_permille);
        self.begin_fade(direction, wait, length, colour, 0);
        if let Some(f) = self.presentation.fade.as_mut() {
            f.line = true;
        }
    }

    /// A line's fade out still in force clears at once (see
    /// [`Self::node_fade`]); counted `line_fade_lifted`.
    fn lift_line_fade(&mut self) {
        let Some(f) = self.presentation.fade else {
            return;
        };
        if !f.line || f.direction != FadeDirection::Out {
            return;
        }
        let from = f.alpha_at(self.tick.0);
        self.start_fade(FadeDirection::In, 0, 0, f.colour, from, 0);
        self.presentation.stats.bump("line_fade_lifted");
    }

    /// Starts a fade between two opacities (see [`Self::set_global_fade`]).
    fn start_fade(
        &mut self,
        direction: FadeDirection,
        wait_ticks: u64,
        length_ticks: u64,
        colour: [u16; 3],
        from: u16,
        to: u16,
    ) {
        let now = self.tick.0;
        self.presentation.entry_fade_from = None;
        let start = now.saturating_add(wait_ticks);
        let end = start.saturating_add(length_ticks);
        self.presentation.fade = Some(FadeState {
            direction,
            colour,
            called: now,
            start,
            end,
            from,
            to,
            line: false,
        });
        let stats = &mut self.presentation.stats;
        stats.longest_fade_ticks = stats.longest_fade_ticks.max(length_ticks);
        let (key, first) = match direction {
            FadeDirection::Out => ("fade_out", &mut stats.first_fade_out),
            FadeDirection::In => ("fade_in", &mut stats.first_fade_in),
        };
        if first.is_none() {
            *first = Some((now, wait_ticks, length_ticks));
        }
        stats.bump(key);
        if wait_ticks > 0 {
            stats.bump("fade_waited");
        }
        if length_ticks == 0 {
            stats.bump("fade_jump");
        }
        self.present(PresentationChange::Fade {
            direction,
            wait_ticks,
            length_ticks,
            colour,
        });
    }

    /// `HoldWorldFadeInForDialog`: does nothing in KotOR I 1.0.3.0 (ADR-0029
    /// amendment 16); counted `ignored_hold_world_fade_in`.
    pub(crate) fn hold_world_fade_in(&mut self) {
        self.presentation.stats.bump("ignored_hold_world_fade_in");
    }

    /// `SetFadeUntilScript` (KotOR II): the fade in force stays until a script
    /// calls `SetGlobalFadeIn`. The two lifts the engine itself makes are
    /// withdrawn: the entry fade-in of a module entered with the screen
    /// covered (`entry_fade_from`, the "extend the level-load fade" use of the
    /// routine's comment) and the lift of a dialogue line's fade out (the fade
    /// becomes a script's: `line` off). A fade that is not there is left alone.
    /// Counted `fade_until_script`. PROVISIONAL: the comment
    /// gives no more than "cannot be lifted under any circumstances".
    pub(crate) fn fade_until_script(&mut self) {
        self.presentation.entry_fade_from = None;
        if let Some(f) = self.presentation.fade.as_mut()
            && f.direction == FadeDirection::Out
        {
            f.line = false;
        }
        self.presentation.stats.bump("fade_until_script");
    }

    // ---- the area ---------------------------------------------------------------

    /// `SetAreaUnescapable`.
    pub(crate) fn set_area_unescapable(&mut self, value: bool) {
        self.presentation.unescapable = value;
        self.presentation.stats.bump("unescapable_set");
        self.present(PresentationChange::Unescapable { value });
    }

    /// `PlayRoomAnimation` (ADR-0029 amendment 4): the room loops its
    /// `scriptloopNN` clip from now, replacing the loop of an earlier call.
    /// `false` (counted `ignored_room_animation`) for an empty room name or an
    /// animation outside 1 to 20. The core keeps no room names of the layout:
    /// a room the area lacks is stored and the frontend ignores it.
    pub(crate) fn room_animation(&mut self, room: &str, animation: i32) -> bool {
        let room = room.trim().to_ascii_lowercase();
        self.presentation.stats.bump("room_animation");
        self.presentation
            .stats
            .room_animations
            .insert(room.clone(), animation);
        if room.is_empty() || !(1..=20).contains(&animation) {
            self.presentation.stats.bump("ignored_room_animation");
            return false;
        }
        self.presentation
            .room_animations
            .insert(room.clone(), animation);
        self.present(PresentationChange::RoomAnimation { room, animation });
        true
    }

    /// `SetReturnStrref`.
    pub(crate) fn set_return_button(&mut self, shown: bool, strref: i32, message_strref: i32) {
        self.presentation.return_button = Some(ReturnButtonView {
            shown,
            strref,
            message_strref,
        });
        self.presentation.stats.bump("return_button");
        self.present(PresentationChange::ReturnButton {
            shown,
            strref,
            message_strref,
        });
    }

    // ---- the camera -------------------------------------------------------------

    /// `SetCameraFacing`: the facing the camera is to look along.
    pub(crate) fn set_camera_facing(&mut self, facing: Facing) {
        let camera = &mut self.presentation.camera;
        camera.facing = Some(facing);
        camera.facing_serial = camera.facing_serial.wrapping_add(1);
        self.presentation.stats.bump("camera_facing");
        self.present(PresentationChange::CameraFacing { facing });
    }

    /// `SetCameraMode` for a party member; `false` (and counted) when the
    /// object is not a party member or the mode is not one of the
    /// `CAMERA_MODE_*` constants.
    pub(crate) fn set_camera_mode(&mut self, who: EntityId, mode: i32) -> bool {
        let lo = self.script_constant("CAMERA_MODE_CHASE_CAMERA", 0);
        let hi = self.script_constant("CAMERA_MODE_STIFF_CHASE_CAMERA", 2);
        if !self.control.party().contains(&who) {
            self.presentation
                .stats
                .bump("ignored_camera_mode_not_party");
            return false;
        }
        if !(lo..=hi).contains(&mode) {
            self.presentation.stats.bump("ignored_camera_mode_invalid");
            return false;
        }
        self.presentation.camera.mode = Some(mode);
        self.presentation.stats.bump("camera_mode");
        self.present(PresentationChange::CameraModeOrder { mode });
        true
    }

    // ---- sound ------------------------------------------------------------------

    /// A music routine on the area.
    pub(crate) fn music_cue(&mut self, cue: MusicCue) {
        let music = &mut self.presentation.music;
        let key = match cue {
            MusicCue::BackgroundPlay => {
                music.background = SoundSwitch::Playing;
                "music_background_play"
            }
            MusicCue::BackgroundStop => {
                music.background = SoundSwitch::Stopped;
                "music_background_stop"
            }
            MusicCue::BackgroundDelay(v) => {
                music.delay = Some(v);
                "music_background_delay"
            }
            MusicCue::BackgroundDay(v) => {
                music.day_track = Some(v);
                "music_background_day"
            }
            MusicCue::BackgroundNight(v) => {
                music.night_track = Some(v);
                "music_background_night"
            }
            MusicCue::BattlePlay => {
                music.battle = SoundSwitch::Playing;
                "music_battle_play"
            }
            MusicCue::BattleStop => {
                music.battle = SoundSwitch::Stopped;
                "music_battle_stop"
            }
            MusicCue::BattleTrack(v) => {
                music.battle_track = Some(v);
                "music_battle_track"
            }
            MusicCue::Volume(v) => {
                music.volume_permille = Some(v);
                "music_volume"
            }
            _ => "music_other",
        };
        self.presentation.stats.bump(key);
        self.present(PresentationChange::Music { cue });
    }

    /// An ambient-sound routine on the area.
    pub(crate) fn ambient_cue(&mut self, cue: AmbientCue) {
        let ambient = &mut self.presentation.ambient;
        let key = match cue {
            AmbientCue::Play => {
                ambient.switch = SoundSwitch::Playing;
                "ambient_play"
            }
            AmbientCue::Stop => {
                ambient.switch = SoundSwitch::Stopped;
                "ambient_stop"
            }
            AmbientCue::DayTrack(v) => {
                ambient.day_track = Some(v);
                "ambient_day_track"
            }
            AmbientCue::NightTrack(v) => {
                ambient.night_track = Some(v);
                "ambient_night_track"
            }
            AmbientCue::DayVolume(v) => {
                ambient.day_volume = Some(v);
                "ambient_day_volume"
            }
            AmbientCue::NightVolume(v) => {
                ambient.night_volume = Some(v);
                "ambient_night_volume"
            }
            _ => "ambient_other",
        };
        self.presentation.stats.bump(key);
        self.present(PresentationChange::Ambient { cue });
    }

    /// Whether `id` is a sound object.
    pub(crate) fn is_sound_object(&self, id: EntityId) -> bool {
        self.entities
            .get(&id)
            .is_some_and(|e| e.kind == EntityKind::Sound)
    }

    /// `SoundObjectSetPosition` (ADR-0029 amendment 28): the sound object
    /// stands at `position`, exactly as given (it is no body: nothing snaps it
    /// to the ground), and the sound it is playing goes with it. The place is
    /// the entity's, so it is saved.
    pub(crate) fn set_sound_position(
        &mut self,
        entity: EntityId,
        position: cotoroid_protocol::Position,
    ) {
        let Some(e) = self.entities.get_mut(&entity) else {
            return;
        };
        e.position = position;
        self.presentation.stats.bump("sound_position");
        self.present(PresentationChange::Sound {
            entity,
            cue: SoundCue::Position { position },
        });
    }

    /// A sound-object routine.
    pub(crate) fn sound_cue(&mut self, entity: EntityId, cue: SoundCue) {
        if matches!(cue, SoundCue::PlaybackRate { .. }) {
            // Presentation only: no state to keep (the saved sound state is unchanged).
            self.presentation.stats.bump("sound_playback_rate");
            self.present(PresentationChange::Sound { entity, cue });
            return;
        }
        let state = self.presentation.sounds.entry(entity).or_default();
        let key = match cue {
            SoundCue::Play => {
                state.playing = true;
                "sound_play"
            }
            SoundCue::Stop => {
                state.playing = false;
                "sound_stop"
            }
            SoundCue::FadeAndStop { .. } => {
                state.playing = false;
                "sound_fade_stop"
            }
            SoundCue::Volume(v) => {
                state.volume = Some(v);
                "sound_volume"
            }
            _ => "sound_other",
        };
        self.presentation.stats.bump(key);
        self.present(PresentationChange::Sound { entity, cue });
    }

    /// `PlaySound(name)`: a named cue at the calling entity's position.
    pub(crate) fn play_sound_named(&mut self, caller: EntityId, name: &str) {
        let name = name.trim().to_ascii_lowercase();
        self.presentation.stats.bump("sound_named");
        self.present(PresentationChange::NamedSound { name, caller });
    }

    /// `PlayRumblePattern`/`StopRumblePattern`.
    pub(crate) fn rumble(&mut self, pattern: i32, start: bool) {
        self.presentation
            .stats
            .bump(if start { "rumble_start" } else { "rumble_stop" });
        self.present(PresentationChange::Rumble { pattern, start });
    }

    // ---- movies, video effects, tutorials, barks ----------------------------------

    /// `PlayMovie`.
    pub(crate) fn play_movie(&mut self, name: &str) {
        let name = name.trim().to_ascii_lowercase();
        self.presentation.stats.bump("movie");
        self.presentation.film_at = Some(self.tick());
        self.present(PresentationChange::Movie { name });
    }

    /// Whether a film asked for a moment ago holds the conversations scripts
    /// start (`GameTraits::conversation_waits_after_film`, ADR-0018
    /// amendment 50).
    pub(crate) fn film_holds_conversations(&self) -> bool {
        let wait = u64::from(self.game.traits().conversation_waits_after_film);
        self.presentation
            .film_at
            .is_some_and(|at| self.tick().0 < at.0.saturating_add(wait))
    }

    /// `QueueMovie`; `false` when the queue is full.
    pub(crate) fn queue_movie(&mut self, name: &str, skippable: bool) -> bool {
        if self.presentation.movie_queue.len() >= MAX_MOVIE_QUEUE {
            self.presentation.stats.bump("ignored_movie_queue_full");
            return false;
        }
        let name = name.trim().to_ascii_lowercase();
        self.presentation
            .movie_queue
            .push((name.clone(), skippable));
        self.presentation.stats.bump("movie_queued");
        self.present(PresentationChange::MovieQueued { name, skippable });
        true
    }

    /// `PlayMovieQueue`: the queue is shown and emptied.
    pub(crate) fn play_movie_queue(&mut self, skippable: bool) {
        let movies = u32::try_from(self.presentation.movie_queue.len()).unwrap_or(u32::MAX);
        self.presentation.movie_queue.clear();
        self.presentation.stats.bump("movie_queue_played");
        self.present(PresentationChange::MovieQueuePlayed { skippable, movies });
    }

    /// `EnableVideoEffect`/`DisableVideoEffect`.
    pub(crate) fn set_video_effect(&mut self, effect: Option<i32>) {
        self.presentation.video_effect = effect;
        self.presentation.stats.bump("video_effect");
        self.present(PresentationChange::VideoEffect { effect });
    }

    /// `ShowTutorialWindow`: a window pops up once; a repeat is counted and
    /// sends nothing.
    pub(crate) fn show_tutorial_window(&mut self, window: i32) {
        if !self.presentation.tutorial_shown.insert(window) {
            self.presentation.stats.bump("tutorial_window_repeat");
            return;
        }
        self.presentation.stats.bump("tutorial_window");
        self.present(PresentationChange::TutorialWindow { window });
    }

    /// `DisplayMessageBox` (ADR-0029 amendment 28): every call pops one up.
    pub(crate) fn show_message_box(&mut self, strref: i32, icon: String) {
        self.presentation.stats.bump("message_box");
        self.present(PresentationChange::MessageBox { strref, icon });
    }

    /// `DisplayDatapad` (ADR-0029 amendment 28): every call pops one up.
    /// `false` when there is no such item.
    pub(crate) fn show_datapad(&mut self, item: ItemId) -> bool {
        if self.items.store.get(item).is_none() {
            return false;
        }
        let text = self.item_text_refs(item);
        self.presentation.stats.bump("datapad");
        self.present(PresentationChange::Datapad { item, text });
        true
    }

    /// `EnableRendering` (ADR-0029 amendment 28): whether a frontend draws
    /// `entity`. Only the picture changes: the object stands, acts, blocks and
    /// can be found as before. The state is the object's own, so it goes with
    /// a party member to the next module, stays with a module that is kept,
    /// and is saved. A call that changes nothing sends no event. Returns
    /// whether it changed.
    pub fn set_object_rendered(&mut self, entity: EntityId, shown: bool) -> bool {
        let Some(e) = self.entities.get_mut(&entity).filter(|e| e.hidden == shown) else {
            return false;
        };
        e.hidden = !shown;
        self.presentation.stats.bump(if shown {
            "rendering_on"
        } else {
            "rendering_off"
        });
        self.present(PresentationChange::Rendering { entity, shown });
        true
    }

    /// Whether a frontend draws `entity` (`EnableRendering`); `false` for one
    /// that does not exist.
    #[must_use]
    pub fn object_rendered(&self, entity: EntityId) -> bool {
        self.entities.get(&entity).is_some_and(|e| !e.hidden)
    }

    /// `BarkString`.
    pub(crate) fn bark_string(&mut self, entity: EntityId, strref: i32) {
        self.presentation.stats.bump("bark");
        self.present(PresentationChange::Bark { entity, strref });
    }

    /// `SetLightsaberPowered`.
    pub(crate) fn set_lightsaber(
        &mut self,
        entity: EntityId,
        overridden: bool,
        powered: bool,
        transition: bool,
    ) {
        self.presentation.lightsabers.insert(
            entity,
            LightsaberState {
                overridden,
                powered,
            },
        );
        self.presentation.stats.bump("lightsaber");
        self.present(PresentationChange::Lightsaber {
            entity,
            overridden,
            powered,
            transition,
        });
    }

    // ---- the scripted attack ----------------------------------------------------

    /// `CutsceneAttack(oTarget, nAnimation, nAttackResult, nDamage)` (`nAnimation` is a row of `animations.2da`) by
    /// `attacker` (ADR-0029 decision 7): the attacker turns to the target and
    /// starts the animation; the result is the script's, no dice are rolled;
    /// a hit (`hit`) deals `damage` at the hit tick of the animation (the
    /// model's `hit` event, else [`DEFAULT_HIT_TICK`] after the call).
    /// `false` (and counted) when either is not a living creature or the
    /// pending list is full.
    pub(crate) fn cutscene_attack(
        &mut self,
        attacker: EntityId,
        target: EntityId,
        animation: i32,
        result: i32,
        damage: i32,
    ) -> bool {
        let creature = |w: &World, id: EntityId| {
            w.entities
                .get(&id)
                .is_some_and(|e| matches!(e.kind, EntityKind::Creature | EntityKind::Player))
        };
        if attacker == target || !creature(self, attacker) || !creature(self, target) {
            self.presentation
                .stats
                .bump("ignored_cutscene_attack_object");
            return false;
        }
        if self.is_dead(attacker) {
            self.presentation.stats.bump("ignored_cutscene_attack_dead");
            return false;
        }
        if self.presentation.hits.len() >= MAX_PENDING_HITS {
            self.presentation.stats.bump("ignored_cutscene_attack_full");
            return false;
        }
        let now = self.tick.0;
        // Turn to the target.
        let here = self.entities.get(&attacker).map(|e| e.position);
        let there = self.entities.get(&target).map(|e| e.position);
        if let (Some(h), Some(t)) = (here, there)
            && let Some(f) = facing_from_direction(t.x_mm - h.x_mm, t.y_mm - h.y_mm)
            && let Some(e) = self.entities.get_mut(&attacker)
        {
            e.facing = f;
        }
        // The animation (a row of `animations.2da`), and when its hit lands.
        let CutsceneClip {
            event,
            attack_clip,
            hit_offset,
        } = self.cutscene_attack_clip(attacker, animation);
        // A ranged clip without a `hit` event fires its discharge profile and
        // the damage lands when the result's shot arrives
        // (ADR-0022 amendment 11).
        let shots = if hit_offset == DEFAULT_HIT_TICK
            && attack_clip.is_some()
            && !self.cutscene_clip_has_hit(attacker, attack_clip.as_deref())
            && self.weapon_profile(attacker).ranged
        {
            let wield = self.combat_wield(attacker);
            self.schedule_shots(attacker, target, attack_clip.as_deref(), wield)
        } else {
            None
        };
        let hit_offset = shots.as_ref().map_or(hit_offset, |s| s.hit_offset);
        // A ranged attacker's bolt, launched at the result's shot (the
        // clip's start without a profile), for a deflection lead below.
        let ranged_attacker = self.weapon_profile(attacker).ranged;
        let bolt_launch = shots
            .as_ref()
            .and_then(|s| s.offsets.get(s.roll as usize).copied())
            .unwrap_or(0);
        let (shot_ticks, roll_shot, shot_hands) =
            shots.map_or((Vec::new(), None, Vec::new()), |s| {
                let ticks = s.offsets.iter().map(|t| Tick(now + t)).collect();
                (ticks, Some(s.roll), s.shot_hands)
            });
        if let Some((clip, ticks)) = event {
            let tick = self.tick();
            self.out.push(CoreEvent::AnimationStarted {
                tick,
                entity: attacker,
                animation: clip,
                looping: false,
                speed_milli: 1000,
                ticks: Some(ticks),
            });
            // The attacker's own clip owns its visual slot until it ends: a
            // reaction booked for it meanwhile finds the slot busy and is
            // skipped, and one waiting for it is dropped, so no reaction cuts
            // a swing short.
            self.combat
                .pending_reactions
                .retain(|p| p.entity != attacker);
            self.combat
                .active_reactions
                .insert(attacker, Tick(now.saturating_add(ticks)));
        }
        let hit_tick = now.saturating_add(hit_offset);
        let hits = [
            self.script_constant("ATTACK_RESULT_HIT_SUCCESSFUL", 1),
            self.script_constant("ATTACK_RESULT_CRITICAL_HIT", 2),
            self.script_constant("ATTACK_RESULT_AUTOMATIC_HIT", 3),
        ];
        let miss = self.script_constant("ATTACK_RESULT_MISS", 4);
        let landed = hits.contains(&result) && damage > 0;
        {
            use crate::combat::AttackResultKind;
            let kind = if result == hits[0] {
                Some(AttackResultKind::Hit)
            } else if result == hits[1] {
                Some(AttackResultKind::Critical)
            } else if result == hits[2] {
                Some(AttackResultKind::Automatic)
            } else if result == miss {
                Some(AttackResultKind::Miss)
            } else {
                None
            };
            let c = self.combatant_mut(attacker);
            c.last_target = Some(target);
            if let Some(k) = kind {
                c.last_result = Some(k);
            }
            if kind.is_none() {
                self.presentation.stats.bump("cutscene_result_not_stored");
            }
        }
        if landed {
            self.presentation.hits.push(ScriptedHit {
                due: hit_tick,
                attacker,
                target,
                damage,
            });
        }
        self.presentation.stats.bump("cutscene_attack");
        let tick = self.tick();
        self.out.push(CoreEvent::CutsceneAttack {
            tick,
            attacker,
            target,
            animation,
            result,
            damage,
            hit_tick: Tick(hit_tick),
            shots: shot_ticks,
            roll_shot,
            shot_hands,
        });
        // The defender answers the attack (B3 of the combat-feel review,
        // ADR-0036 amendments 1 and 5): a reaction the tables author for the
        // attacker's clip starts together with that clip, the
        // ready or parry response of the mapping for a blow that lands
        // and a parry or dodge for a miss; a generic fallback waits for
        // the hit event. A parried or deflected result (the script names the defender's
        // block; K1CP passes 8 once and 9 four times) is answered like a miss, with the defender's
        // dodge or parry, and deals nothing. Provisional: the original's clip for it is unknown.
        // Any other result (resisted, failed) is not shown, and counted.
        let blocked = [
            self.script_constant("ATTACK_RESULT_PARRIED", 8),
            self.script_constant("ATTACK_RESULT_DEFLECTED", 9),
        ];
        let (is_hit, is_miss) = (
            hits.contains(&result),
            result == miss || blocked.contains(&result),
        );
        if blocked.contains(&result) {
            self.presentation.stats.bump("cutscene_result_blocked");
        } else if !is_hit && !is_miss {
            self.presentation.stats.bump("cutscene_result_no_reaction");
        }
        if is_hit || is_miss {
            match attack_clip {
                Some(clip) => {
                    if let Ok(rx) = self.schedule_reaction_deflecting(
                        ReactionOrigin::Cutscene,
                        target,
                        &clip,
                        is_hit,
                        hit_offset,
                        true,
                        (ranged_attacker && blocked.contains(&result)).then_some(bolt_launch),
                    ) && rx.start_tick == tick
                    {
                        self.out.push(CoreEvent::AnimationStarted {
                            tick,
                            entity: target,
                            animation: rx.clip,
                            looping: false,
                            speed_milli: 1000,
                            ticks: Some(rx.ticks),
                        });
                    }
                }
                None => self.presentation.stats.bump("cutscene_reaction_no_clip"),
            }
        }
        true
    }

    /// The clip that `CutsceneAttack`'s `animation` plays on `attacker`
    /// (ADR-0029 amendment 2): the argument is a row of
    /// `animations.2da` (the `name` column is the clip, as KotOR.js reads
    /// it), not an `ANIMATION_*` constant. The clip is resolved on the
    /// attacker's model by [`crate::script::animation::ModelAnimations::resolve`]; the hit is at the
    /// clip's `hit` event, else [`DEFAULT_HIT_TICK`]. A row that is out of
    /// range, has no name or names a clip the model lacks plays nothing and
    /// is counted; the scripted damage lands at the default tick all the same.
    fn cutscene_clip_has_hit(&self, attacker: EntityId, clip: Option<&str>) -> bool {
        clip.is_some_and(|clip| {
            self.script
                .as_deref()
                .and_then(|s| s.animations.get(&attacker))
                .is_some_and(|m| m.event_time(clip, crate::combat::HIT_EVENT).is_some())
        })
    }

    /// The clip of an attack request whose animation has no name (ADR-0029
    /// amendment 25): the attacker's idle, resolved on its model as the idle
    /// cue is. The hit still lands at the default tick and no reaction follows.
    fn cutscene_idle_clip(&mut self, attacker: EntityId) -> CutsceneClip {
        let none = CutsceneClip {
            event: None,
            attack_clip: None,
            hit_offset: DEFAULT_HIT_TICK,
        };
        let Some(model) = self
            .script
            .as_deref()
            .and_then(|s| s.animations.get(&attacker))
            .cloned()
        else {
            return none;
        };
        let Some(idle) = model.resolve(&["pause1", "cpause1"]) else {
            return none;
        };
        let ticks = scaled_ticks(idle.usable_length().unwrap_or(1.0), 1000);
        self.presentation
            .stats
            .bump("cutscene_animation_idle_fallback");
        CutsceneClip {
            event: Some((idle.name, ticks)),
            ..none
        }
    }

    fn cutscene_attack_clip(&mut self, attacker: EntityId, row: i32) -> CutsceneClip {
        const NONE: CutsceneClip = CutsceneClip {
            event: None,
            attack_clip: None,
            hit_offset: DEFAULT_HIT_TICK,
        };
        let catalog = &self.combat.animation_catalog;
        let Some(name) = catalog.row_name(row).map(str::to_owned) else {
            let key = if !catalog.has_row_names() {
                "cutscene_animation_no_table"
            } else if usize::try_from(row).is_ok_and(|r| r < catalog.row_names().len()) {
                "cutscene_animation_row_empty"
            } else {
                "cutscene_animation_row_out_of_range"
            };
            self.presentation.stats.bump(key);
            return self.cutscene_idle_clip(attacker);
        };
        let Some(model) = self
            .script
            .as_deref()
            .and_then(|s| s.animations.get(&attacker))
            .cloned()
        else {
            self.presentation.stats.bump("cutscene_animation_no_model");
            return NONE;
        };
        let Some(resolved) = model.resolve(&[name.as_str()]) else {
            self.presentation
                .stats
                .bump("cutscene_animation_clip_missing");
            return NONE;
        };
        let usable = resolved.usable_length();
        let ticks = scaled_ticks(usable.unwrap_or(1.0), 1000);
        if let Some(state) = self.script.as_mut() {
            state.stats.animations_started += 1;
            if usable.is_none() {
                state.stats.animation_length_unavailable += 1;
            }
        }
        if resolved.fell_back {
            // The model lacks the clip and plays its terminal `default`; the
            // hit and the defender's reaction have no clip to follow.
            self.presentation
                .stats
                .bump("cutscene_animation_fell_back_to_default");
            return CutsceneClip {
                event: Some((resolved.name, ticks)),
                attack_clip: None,
                hit_offset: DEFAULT_HIT_TICK,
            };
        }
        self.presentation.stats.bump("cutscene_animation_clip");
        let hit_offset = model
            .event_time(&resolved.name, crate::combat::HIT_EVENT)
            .map_or(DEFAULT_HIT_TICK, |seconds| scaled_ticks(seconds, 1000));
        CutsceneClip {
            attack_clip: Some(resolved.name.clone()),
            event: Some((resolved.name, ticks)),
            hit_offset,
        }
    }

    /// The fade-in the engine gives a module that is entered with the screen
    /// covered (decision 2 of ADR-0029): it starts in the first tick after
    /// the arrival whose scripts have run, from the opacity the screen has,
    /// over [`ENTRY_FADE_IN_TICKS`]. A script of the new module that asks for
    /// a fade in that tick has already replaced it. A fade out does not cancel it
    /// (amendment 9).
    fn entry_fade_phase(&mut self, now: u64) {
        let Some(arrived) = self.presentation.entry_fade_from else {
            return;
        };
        if now <= arrived {
            return;
        }
        let colour = self.presentation.fade.map_or([0; 3], |f| f.colour);
        let from = self.presentation.fade_alpha(now);
        self.presentation.stats.bump("entry_fade_in");
        self.start_fade(FadeDirection::In, 0, ENTRY_FADE_IN_TICKS, colour, from, 0);
    }

    // ---- the phase ----------------------------------------------------------------

    /// The presentation phase of a tick (after the dialogue phase, before the
    /// transition): scripted hits that are due land, in the order they were
    /// made, and a finished fade in is forgotten.
    pub(crate) fn presentation_phase(&mut self) {
        let now = self.tick.0;
        if self
            .presentation
            .fade
            .is_some_and(|f| f.is_settled_clear(now))
        {
            self.presentation.fade = None;
        }
        self.entry_fade_phase(now);
        if self.presentation.hits.is_empty() {
            return;
        }
        let (due, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.presentation.hits)
            .into_iter()
            .partition(|h| h.due <= now);
        self.presentation.hits = waiting;
        for hit in due {
            if !self.entities.contains_key(&hit.target) || self.is_dead(hit.target) {
                self.presentation.stats.bump("cutscene_hit_dropped");
                continue;
            }
            let damage_type = self.script_constant("DAMAGE_TYPE_UNIVERSAL", 8);
            self.apply_damage(
                hit.target,
                Some(hit.attacker),
                hit.damage,
                damage_type,
                DamageCause::Cutscene,
            );
            self.presentation.stats.bump("cutscene_hit");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creature::CreatureSheet;
    use crate::faction::ReputeTable;
    use crate::world::World;
    use cotoroid_protocol::{EntityKind, Facing, Position, SoundSwitch};

    fn fade(direction: FadeDirection, now: u64, wait: u64, length: u64, current: u16) -> FadeState {
        let (from, to) = match direction {
            FadeDirection::Out => (current, FULL),
            FadeDirection::In => (FULL, 0),
        };
        FadeState {
            direction,
            colour: [0; 3],
            called: now,
            start: now + wait,
            end: now + wait + length,
            from,
            to,
            line: false,
        }
    }

    #[test]
    fn a_fade_out_rises_linearly_after_its_wait() {
        let f = fade(FadeDirection::Out, 100, 30, 90, 0);
        assert_eq!(f.alpha_at(100), 0);
        assert_eq!(f.alpha_at(129), 0);
        assert_eq!(f.alpha_at(130), 0);
        assert_eq!(f.alpha_at(175), 500);
        assert_eq!(f.alpha_at(219), 988);
        assert_eq!(f.alpha_at(220), 1000);
        assert_eq!(f.alpha_at(10_000), 1000);
        assert_eq!(f.phase_at(129), FadePhase::Waiting);
        assert_eq!(f.phase_at(130), FadePhase::Ramping);
        assert_eq!(f.phase_at(220), FadePhase::Held);
    }

    #[test]
    fn a_fade_in_starts_covered_and_ends_clear() {
        let f = fade(FadeDirection::In, 10, 60, 120, 0);
        assert_eq!(f.alpha_at(10), 1000);
        assert_eq!(f.alpha_at(69), 1000);
        assert_eq!(f.alpha_at(70), 1000);
        assert_eq!(f.alpha_at(130), 500);
        assert_eq!(f.alpha_at(190), 0);
        assert_eq!(f.phase_at(190), FadePhase::Clear);
        assert!(f.is_settled_clear(190));
        assert!(!f.is_settled_clear(189));
    }

    #[test]
    fn a_fade_of_length_zero_jumps_when_its_wait_ends() {
        let f = fade(FadeDirection::Out, 5, 2, 0, 0);
        assert_eq!(f.alpha_at(6), 0);
        assert_eq!(f.alpha_at(7), 1000);
        let g = fade(FadeDirection::In, 5, 0, 0, 0);
        assert_eq!(g.alpha_at(5), 0);
    }

    #[test]
    fn a_fade_out_continues_from_the_current_opacity() {
        let f = fade(FadeDirection::Out, 0, 0, 100, 400);
        assert_eq!(f.alpha_at(0), 400);
        assert_eq!(f.alpha_at(50), 700);
        assert_eq!(f.alpha_at(100), 1000);
    }

    #[test]
    fn colours_are_thousandths_half_to_even_and_clamped() {
        assert_eq!(colour_permille(0.0), 0);
        assert_eq!(colour_permille(1.0), 1000);
        assert_eq!(colour_permille(0.5), 500);
        assert_eq!(colour_permille(-3.0), 0);
        assert_eq!(colour_permille(7.0), 1000);
        assert_eq!(colour_permille(f32::NAN), 0);
        assert_eq!(colour_permille(f32::INFINITY), 1000);
    }

    #[test]
    fn the_default_view_is_clear_and_empty() {
        let v = PresentationState::default().view(5);
        assert_eq!(v, PresentationView::default());
        assert_eq!(v.fade.phase, FadePhase::Clear);
    }

    #[test]
    fn battle_music_requires_a_linked_hostile_combatant_involving_the_party() {
        let mut world = World::new(1);
        let party = world.spawn(
            EntityKind::Player,
            Position::new(0, 0, 0),
            Facing(0),
            1,
            None,
        );
        let ally = world.spawn(
            EntityKind::Creature,
            Position::new(0, 0, 0),
            Facing(0),
            1,
            None,
        );
        let hostile_a = world.spawn(
            EntityKind::Creature,
            Position::new(0, 0, 0),
            Facing(0),
            1,
            None,
        );
        let hostile_b = world.spawn(
            EntityKind::Creature,
            Position::new(0, 0, 0),
            Facing(0),
            1,
            None,
        );
        for (id, faction) in [(party, 0), (ally, 0), (hostile_a, 1), (hostile_b, 2)] {
            world.entities.get_mut(&id).unwrap().sheet = Some(CreatureSheet {
                faction,
                ..CreatureSheet::default()
            });
        }
        world.set_faction_table(ReputeTable::from_matrix(vec![
            vec![100, 0, 50],
            vec![50, 100, 0],
            vec![50, 0, 100],
        ]));
        world.set_test_party(party, vec![party, ally]);

        // A party member and an ally are in combat, as are two unrelated
        // hostile creatures. Their independent links must not start battle
        // music for the party.
        for id in [party, ally, hostile_a, hostile_b] {
            world.combatant_mut(id).combat_until = Some(100);
        }
        world.combatant_mut(party).last_target = Some(ally);
        world.combatant_mut(hostile_a).last_target = Some(hostile_b);
        world.combatant_mut(hostile_b).last_hostile_actor = Some(hostile_a);
        assert!(!world.presentation_view().music.battle_music_active);

        // A direct hostile link involving the party activates the effective
        // switch, even though the battle track itself remains Default.
        world.combatant_mut(party).last_target = Some(hostile_a);
        world.combatant_mut(hostile_a).last_hostile_actor = Some(party);
        let snapshot = world.snapshot();
        assert!(snapshot.presentation.music.battle_music_active);
        let json = serde_json::to_value(&snapshot).unwrap();
        assert_eq!(json["presentation"]["music"]["battle_music_active"], true);
        let active_hash = crate::determinism_hash(&[], &snapshot).unwrap();
        let mut inactive = snapshot.clone();
        inactive.presentation.music.battle_music_active = false;
        assert_ne!(
            active_hash,
            crate::determinism_hash(&[], &inactive).unwrap(),
            "the effective audio state participates in determinism hashes"
        );

        // Explicit script switches take priority and the auto switch returns
        // to the background once the hostile pair leaves its combat window.
        world.presentation.music.battle = SoundSwitch::Stopped;
        assert!(!world.presentation_view().music.battle_music_active);
        world.presentation.music.battle = SoundSwitch::Playing;
        assert!(world.presentation_view().music.battle_music_active);
        world.presentation.music.battle = SoundSwitch::Default;
        world.combatant_mut(party).combat_until = None;
        world.combatant_mut(hostile_a).combat_until = None;
        assert!(!world.presentation_view().music.battle_music_active);
    }
}

/// The playback rate in thousandths for a sound's meter value `M`: `1 + M/3`,
/// held to 0.5 through 2.0 (the meter range is 0 to 9
/// and the rate path 0.5 through 2.0). Integer arithmetic on the value
/// rounded to thousandths, so the same script gives the same event everywhere;
/// a NaN reads as 0.
#[must_use]
pub fn playback_rate_milli(meter: f32) -> u16 {
    let m_milli = if meter.is_finite() {
        (f64::from(meter).clamp(-1000.0, 1000.0) * 1000.0).round() as i64
    } else {
        0
    };
    (1000 + m_milli / 3).clamp(500, 2000) as u16
}

#[cfg(test)]
mod playback_rate_tests {
    use super::playback_rate_milli;

    #[test]
    fn rate_is_one_plus_a_third_of_the_meter_held_to_the_range() {
        assert_eq!(playback_rate_milli(0.0), 1000);
        assert_eq!(playback_rate_milli(1.5), 1500);
        assert_eq!(playback_rate_milli(3.0), 2000);
        assert_eq!(playback_rate_milli(9.0), 2000);
        assert_eq!(playback_rate_milli(-6.0), 500);
        assert_eq!(playback_rate_milli(f32::NAN), 1000);
        assert_eq!(playback_rate_milli(f32::INFINITY), 1000);
    }
}
