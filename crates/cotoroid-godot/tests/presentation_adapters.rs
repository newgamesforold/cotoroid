// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The presentation state through the stepper (protocol v10, ADR-0029),
//! without a Godot process: a module-load script fades out, orders the
//! camera and flags the area; the stepper's snapshot carries it, the
//! engine-free helpers turn it into a colour and a yaw, and the run replays
//! to the same hash.

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_core::synthetic::{self, SYNTHETIC_MODULE};
use cotoroid_core::{World, load_module};
use cotoroid_formats::gff::{Gff, ResRef, Value};
use cotoroid_formats::ncs::{Ncs, Opcode, Operands};
use cotoroid_godot::presentation::{camera_order_yaw, fade_rgba, presentation_text};
use cotoroid_godot::stepper::{Stepper, StepperConfig};
use cotoroid_ncs::ActionRegistry;
use cotoroid_protocol::{Facing, FadePhase};
use cotoroid_resources::{
    MemoryProvider, ProviderKind, ResourceKey, ResourceManager, SharedProvider,
};

const NSS: &[u8] = include_bytes!("../../cotoroid-core/tests/fixtures/synthetic_world.nss");
const DT: f64 = 1.0 / 60.0;

enum Arg {
    F(f32),
    I(i32),
}

/// A script of void routine calls with constant arguments.
fn script(calls: &[(&str, Vec<Arg>)]) -> Vec<u8> {
    let reg = ActionRegistry::from_nss_bytes(NSS).unwrap();
    let mut ops = Vec::new();
    for (name, args) in calls {
        let id = reg.routine_by_name(name).unwrap().id;
        for a in args.iter().rev() {
            match a {
                Arg::F(v) => ops.push((Opcode::ConstF, Operands::Float(v.to_bits()))),
                Arg::I(v) => ops.push((Opcode::ConstI, Operands::Int(*v))),
            }
        }
        ops.push((
            Opcode::Action,
            Operands::Action {
                routine: id,
                arg_count: u8::try_from(args.len()).unwrap(),
            },
        ));
    }
    ops.push((Opcode::Retn, Operands::None));
    Ncs::assemble(ops).unwrap().to_bytes().unwrap()
}

fn world() -> World {
    let mut files: BTreeMap<String, Vec<u8>> = synthetic::module_files().into_iter().collect();
    files.insert("nwscript.nss".into(), NSS.to_vec());
    // 0.5 s wait, 1 s length, red; camera east (script degrees 0); flag.
    files.insert(
        "t_load.ncs".into(),
        script(&[
            (
                "SetGlobalFadeOut",
                vec![
                    Arg::F(0.5),
                    Arg::F(1.0),
                    Arg::F(1.0),
                    Arg::F(0.0),
                    Arg::F(0.0),
                ],
            ),
            ("SetCameraFacing", vec![Arg::F(0.0)]),
            ("SetAreaUnescapable", vec![Arg::I(1)]),
        ]),
    );
    let mut ifo = Gff::parse(&files["module.ifo"]).unwrap();
    ifo.root
        .push("Mod_OnModLoad", Value::ResRef(ResRef::new("t_load")));
    files.insert("module.ifo".into(), ifo.to_bytes().unwrap());
    let mut p = MemoryProvider::new("synthetic", ProviderKind::Override);
    for (name, bytes) in &files {
        p.push(ResourceKey::parse(name).expect("key"), bytes.clone());
    }
    let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
    layers.insert(ProviderKind::Override, vec![Arc::new(p)]);
    let manager = ResourceManager::from_layers(layers).expect("stack");
    load_module(&manager, SYNTHETIC_MODULE, 0)
        .expect("module")
        .world
}

fn stepper() -> Stepper {
    Stepper::with_world(
        world(),
        StepperConfig {
            record: true,
            ..StepperConfig::new(0)
        },
    )
}

fn advance(s: &mut Stepper, ticks: u32) {
    for _ in 0..ticks {
        s.advance(DT);
    }
}

#[test]
fn the_snapshot_carries_the_fade_the_camera_order_and_the_flag() {
    let mut s = stepper();
    advance(&mut s, 1);
    let p = s.snapshot().presentation.clone();
    assert_eq!(p.fade.phase, FadePhase::Waiting);
    assert_eq!(fade_rgba(&p.fade), [1.0, 0.0, 0.0, 0.0]);
    assert!(p.unescapable);
    assert_eq!(p.camera.facing, Some(Facing(49_152)));
    assert_eq!(p.camera.facing_serial, 1);
    let yaw = camera_order_yaw(&p.camera).unwrap();
    assert!((yaw - 1.5 * std::f64::consts::PI).abs() < 1e-9, "{yaw}");
    // Wait 30 ticks, then 60 to cover: half way at tick 61.
    advance(&mut s, 60);
    let half = fade_rgba(&s.snapshot().presentation.fade);
    assert_eq!(half[3], 0.5);
    advance(&mut s, 30);
    let p = &s.snapshot().presentation;
    assert_eq!(p.fade.phase, FadePhase::Held);
    assert_eq!(fade_rgba(&p.fade)[3], 1.0);
    assert!(presentation_text(p).starts_with("fade Held Out alpha 1000 | unescapable true"));
}

#[test]
fn the_stepper_replays_to_the_same_hash() {
    let mut a = stepper();
    let mut b = stepper();
    advance(&mut a, 200);
    advance(&mut b, 200);
    let (ha, hb) = (
        a.determinism_hash().unwrap().unwrap(),
        b.determinism_hash().unwrap().unwrap(),
    );
    assert_eq!(ha, hb);
}
