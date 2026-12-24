// SPDX-License-Identifier: GPL-3.0-or-later

//! The galaxy-map routines (ADR-0040, `specs/travel.md` section 9), bound by
//! name and signature with the core's other world routines (registered from
//! `routines.rs`). The state and the screen are `crate::galaxy`.
//!
//! * `ShowGalaxyMap(nPlanet)` selects the planet and asks for the screen.
//! * `SetPlanetAvailable` and `SetPlanetSelectable` set a planet's flags;
//!   `GetPlanetAvailable` and `GetPlanetSelectable` read them. A planet
//!   number that is not a row of the planet table changes nothing and
//!   answers false (counted).
//! * `GetSelectedPlanet()` is the selected row, -1 before the first
//!   `ShowGalaxyMap` call (or the row an original save kept).
//! * `GetIsLiveContentAvailable(nPkg)` is true when Live package `nPkg`'s module is
//!   installed in the module source (ADR-0040 amendment 1);
//!   false without a source or for a package number outside 1..=6.
//!
//! Nothing here names a planet, global or module of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue};

use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Int as I, Void};

/// `(name, return type, parameter types, handler)` of the galaxy routines
/// (K1 `nwscript.nss` signatures).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("ShowGalaxyMap", Void, &[I], show_galaxy_map),
    ("SetPlanetSelectable", Void, &[I, I], set_planet_selectable),
    ("GetPlanetSelectable", I, &[I], get_planet_selectable),
    ("SetPlanetAvailable", Void, &[I, I], set_planet_available),
    ("GetPlanetAvailable", I, &[I], get_planet_available),
    ("GetSelectedPlanet", I, &[], get_selected_planet),
    (
        "GetIsLiveContentAvailable",
        I,
        &[I],
        get_is_live_content_available,
    ),
];

fn arg_int(c: &ActionCall<'_>, i: usize) -> i32 {
    match c.args.get(i) {
        Some(HostValue::Int(v)) => *v,
        _ => 0,
    }
}

fn b(v: bool) -> HostValue {
    HostValue::Int(i32::from(v))
}

/// `ShowGalaxyMap(nPlanet)`.
fn show_galaxy_map(w: &mut World, c: ActionCall<'_>) -> R {
    let _ = w.galaxy_request_screen(arg_int(&c, 0));
    Ok(HostValue::Void)
}

/// `SetPlanetSelectable(nPlanet, bSelectable)`.
fn set_planet_selectable(w: &mut World, c: ActionCall<'_>) -> R {
    w.galaxy_set_selectable(arg_int(&c, 0), arg_int(&c, 1) != 0);
    Ok(HostValue::Void)
}

/// `GetPlanetSelectable(nPlanet)`.
fn get_planet_selectable(w: &mut World, c: ActionCall<'_>) -> R {
    Ok(b(w.galaxy_is_selectable(arg_int(&c, 0))))
}

/// `SetPlanetAvailable(nPlanet, bAvailable)`.
fn set_planet_available(w: &mut World, c: ActionCall<'_>) -> R {
    w.galaxy_set_available(arg_int(&c, 0), arg_int(&c, 1) != 0);
    Ok(HostValue::Void)
}

/// `GetPlanetAvailable(nPlanet)`.
fn get_planet_available(w: &mut World, c: ActionCall<'_>) -> R {
    Ok(b(w.galaxy_is_available(arg_int(&c, 0))))
}

/// `GetSelectedPlanet()`.
fn get_selected_planet(w: &mut World, _c: ActionCall<'_>) -> R {
    Ok(HostValue::Int(w.galaxy().selected()))
}

/// The module of Live package `n` (1..=6): the platform rule of `k_pebn_exithawk`, which
/// sends planet codes 55, 60 .. 80 to `liv_m99aa`..`liv_m99af` (ADR-0040 amendment 1).
fn live_package_module(n: i32) -> Option<String> {
    let i = u8::try_from(n.checked_sub(1)?).ok().filter(|i| *i < 6)?;
    Some(format!("liv_m99a{}", char::from(b'a' + i)))
}

/// `GetIsLiveContentAvailable(nPkg)`: whether the package's module is installed;
/// counted.
fn get_is_live_content_available(w: &mut World, c: ActionCall<'_>) -> R {
    w.galaxy.stats.live_content_asked += 1;
    let here = live_package_module(arg_int(&c, 0))
        .zip(w.transit.source.as_ref())
        .is_some_and(|(m, s)| s.has_module(&m));
    Ok(b(here))
}
