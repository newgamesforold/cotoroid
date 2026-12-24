// SPDX-License-Identifier: GPL-3.0-or-later

//! The module-transition routines (ADR-0023, `specs/transitions.md`),
//! bound by name and signature with the core's other world routines
//! (registered from `routines.rs`).
//!
//! `StartNewModule` only *requests* a transition: the world changes module
//! at the end of the tick, after the calling script has finished (reone
//! `Game::scheduleModuleTransition`; KotOR.js ignores a second request while
//! one is loading). Nothing here names a module, tag or resref of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue, ObjectId, ScriptString};
use cotoroid_protocol::{EntityKind, ScriptObject, TransitionSource};

use super::objects;
use crate::transition::TransitionRequest;
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Object as O, String as S, Void};

/// `(name, return type, parameter types, handler)` of every transition
/// routine (K1 `nwscript.nss` signatures: `StartNewModule` takes a module,
/// a waypoint and six movie names).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    (
        "StartNewModule",
        Void,
        &[S, S, S, S, S, S, S, S],
        start_new_module,
    ),
    ("GetModuleFileName", S, &[], get_module_file_name),
    ("GetTransitionTarget", O, &[O], get_transition_target),
];

fn text(c: &ActionCall<'_>, i: usize) -> String {
    match c.args.get(i) {
        Some(HostValue::String(s)) => String::from_utf8_lossy(s.as_bytes()).trim().to_owned(),
        _ => String::new(),
    }
}

/// `StartNewModule(sModuleName, sWayPoint, sMovie1 ... sMovie6)`: asks for a
/// transition to the module, arriving at the waypoint with that tag (empty:
/// the module's entry point). The movie names (arguments 3 to 8) that are not
/// empty are presentation `Movie` events, in order, at the call (ADR-0023
/// amendment 5); the core blocks nothing and the transition is unchanged.
fn start_new_module(w: &mut World, c: ActionCall<'_>) -> R {
    for i in 2..8 {
        let movie = text(&c, i);
        if !movie.is_empty() {
            w.play_movie(&movie);
        }
    }
    let request = TransitionRequest {
        source: TransitionSource::Script,
        module: text(&c, 0),
        waypoint: text(&c, 1),
    };
    w.request_transition(request);
    Ok(HostValue::Void)
}

/// `GetModuleFileName()`: the loaded module's resref, lowercase (the module
/// name `StartNewModule` takes).
fn get_module_file_name(w: &mut World, _c: ActionCall<'_>) -> R {
    let name = w.module_name().unwrap_or_default().to_owned();
    Ok(HostValue::String(ScriptString::from(name.as_str())))
}

/// `GetTransitionTarget(oTransition)`: the object a door or trigger links to
/// in the loaded module: the waypoint with the `LinkedTo` tag, else any other
/// object with it. `OBJECT_INVALID` for an object with no link, a link that
/// names no tag, and a link to another module (its objects are not loaded).
fn get_transition_target(w: &mut World, c: ActionCall<'_>) -> R {
    let invalid = HostValue::Object(ObjectId::INVALID);
    let Some(ScriptObject::Entity(from)) = (match c.args.first() {
        Some(HostValue::Object(o)) => objects::decode(*o),
        _ => None,
    }) else {
        return Ok(invalid);
    };
    if !w.contains(from) {
        return Ok(invalid);
    }
    let Some(link) = w.link_of(from) else {
        return Ok(invalid);
    };
    let (Some(tag), None) = (link.target.clone(), link.module.as_ref()) else {
        return Ok(invalid);
    };
    let found = w.module_view().and_then(|view| {
        [true, false].into_iter().find_map(|waypoints_only| {
            view.entities.iter().find_map(|d| {
                let same = d
                    .tag
                    .as_deref()
                    .is_some_and(|t| t.eq_ignore_ascii_case(&tag));
                (same
                    && d.id != view.player
                    && (d.kind == EntityKind::Waypoint) == waypoints_only
                    && w.contains(d.id))
                .then_some(d.id)
            })
        })
    });
    Ok(HostValue::Object(found.map_or(ObjectId::INVALID, |id| {
        objects::encode(ScriptObject::Entity(id))
    })))
}
