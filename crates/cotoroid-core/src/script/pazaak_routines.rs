// SPDX-License-Identifier: GPL-3.0-or-later

//! The Pazaak routines (ADR-0043), bound by name and signature with the
//! core's other world routines (registered from `routines.rs`). The match is
//! `crate::pazaak`.
//!
//! * `PlayPazaak(nOpponentPazaakDeck, sEndScript, nMaxWager, bShowTutorial,
//!   oOpponent)` asks for a match: the opponent's deck is a row of
//!   `pazaakdecks.2da`, `sEndScript` runs when the match is over, `nMaxWager`
//!   is the largest stake (0: none) and `oOpponent` defaults to the caller.
//!   A call while a match is asked for or open is refused (counted).
//! * `GetLastPazaakResult()` is 1 after a won match and 0 after a lost or
//!   abandoned one (and before any match).
//!
//! Nothing here names a module, script or global of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue, ObjectId};
use cotoroid_protocol::ScriptObject;

use super::objects;
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Int as I, Object as O, String as S, Void};

/// `(name, return type, parameter types, handler)` of the Pazaak routines
/// (K1 `nwscript.nss` signatures).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("PlayPazaak", Void, &[I, S, I, I, O], play_pazaak),
    ("GetLastPazaakResult", I, &[], get_last_pazaak_result),
];

fn arg_int(c: &ActionCall<'_>, i: usize) -> i32 {
    match c.args.get(i) {
        Some(HostValue::Int(v)) => *v,
        _ => 0,
    }
}

fn arg_string(c: &ActionCall<'_>, i: usize) -> String {
    match c.args.get(i) {
        Some(HostValue::String(s)) => String::from_utf8_lossy(s.as_bytes()).into_owned(),
        _ => String::new(),
    }
}

fn arg_object(c: &ActionCall<'_>, i: usize) -> ObjectId {
    match c.args.get(i) {
        Some(HostValue::Object(o)) => *o,
        _ => ObjectId::INVALID,
    }
}

/// `PlayPazaak(nOpponentPazaakDeck, sEndScript, nMaxWager, bShowTutorial, oOpponent)`.
fn play_pazaak(w: &mut World, c: ActionCall<'_>) -> R {
    let opponent = match objects::decode(arg_object(&c, 4)) {
        Some(ScriptObject::Entity(e)) if w.contains(e) => Some(e),
        _ => None,
    };
    let _ = w.pazaak_request(
        arg_int(&c, 0),
        &arg_string(&c, 1),
        arg_int(&c, 2),
        arg_int(&c, 3) != 0,
        opponent,
    );
    Ok(HostValue::Void)
}

/// `GetLastPazaakResult()`.
fn get_last_pazaak_result(w: &mut World, _c: ActionCall<'_>) -> R {
    w.pazaak.stats.result_reads += 1;
    Ok(HostValue::Int(w.pazaak().last_result()))
}
