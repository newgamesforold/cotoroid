// SPDX-License-Identifier: GPL-3.0-or-later
//! Grenades of every kind, and what runs between two people.

mod common;
mod fx_stage;

use cotoroid_protocol::{Position, PresentationChange};
use fx_stage::{Stage, effect};
use siloxide::prelude::*;

type Checked = Result<(), BoxError>;

fn throw(stage: &mut Stage, name: &str, x_mm: i64) {
    stage.present(PresentationChange::VisualEffectAtLocation {
        effect: effect(name),
        position: Position {
            x_mm,
            y_mm: 2700,
            z_mm: 0,
        },
        permanent: false,
        ticks: 0,
        spell: None,
        creator: None,
    });
}

/// Let a grenade go off, look at it at some moments, and see that nothing but marks stays.
fn explode(name: &str, moments: &[f32], marks: usize) -> Checked {
    let mut stage = Stage::new()?;
    throw(&mut stage, name, 3900);
    let mut now = 0.0;
    for (n, moment) in moments.iter().enumerate() {
        stage.robot.pass(moment - now)?;
        now = *moment;
        stage.picture(&format!("{}_{n}", name.to_lowercase()))?;
        assert!(stage.effects().count()[0] > 0, "{name} is over at {moment}");
    }
    stage.robot.pass(6.2 - now)?;
    assert_eq!(
        stage.effects().count(),
        [0, marks],
        "{name} leaves something"
    );
    Ok(())
}

#[test]
fn a_grenade_burns_and_leaves_a_mark() -> Checked {
    explode("FRAGMENTATION", &[0.07, 0.3, 0.8, 1.2], 1)
}

#[test]
fn a_thermal_grenade_is_larger() -> Checked {
    explode("THERMAL", &[0.1, 0.5], 1)
}

#[test]
fn plasma_is_violet() -> Checked {
    explode("PLASMA", &[0.1, 0.4], 1)
}

#[test]
fn a_cryoban_grenade_freezes() -> Checked {
    explode("CRYOBAN", &[0.1, 0.4, 0.9], 0)
}

#[test]
fn an_ion_grenade_crackles() -> Checked {
    explode("GRENADE_ION", &[0.1, 0.4], 0)
}

#[test]
fn a_stun_grenade_flashes() -> Checked {
    explode("GRENADE_STUN", &[0.04, 0.35], 0)
}

#[test]
fn a_sonic_grenade_sends_waves() -> Checked {
    explode("SONIC", &[0.15, 0.5], 0)
}

#[test]
fn poison_hangs_and_glue_sticks() -> Checked {
    explode("POISON", &[0.4, 2.0], 0)?;
    explode("ADHESIVE", &[0.2, 1.2], 0)
}
