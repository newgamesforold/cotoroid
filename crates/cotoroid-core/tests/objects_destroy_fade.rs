// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! `DestroyObject(oDestroy, fDelay, bNoFade, fDelayUntilFade)` (ADR-0012
//! amendment 17): without `bNoFade` the core announces a `FadeOut`
//! presentation change just before the `EntityDestroyed` of the same tick;
//! the removal itself is timed by `fDelay` alone. Synthetic scripts only.

use crate::perception_common;
use crate::scripts_common;

use cotoroid_core::script::Job;
use cotoroid_core::world_save::without_debug;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{World, determinism_hash};
use cotoroid_protocol::{CoreEvent, EntityId, PresentationChange};
use cotoroid_resources::ResourceManager;
use cotoroid_save::native::NativeSave;
use perception_common::{by_tag, load, module};
use scripts_common::{E, TestModule, d, tag};

fn destroy(delay: f32, no_fade: i32, until_fade: f32) -> scripts_common::St {
    d(
        "DestroyObject",
        vec![
            tag("SYN_CREATURE"),
            E::F(delay),
            E::I(no_fade),
            E::F(until_fade),
        ],
    )
}

fn module_with(call: scripts_common::St) -> TestModule {
    let mut m = module();
    m.script("t_destroy", vec![call]);
    m.on_module_load("t_destroy");
    m
}

fn run_events(w: &mut World, n: u64) -> Vec<CoreEvent> {
    perception_common::run(w, n)
}

fn fade_of(events: &[CoreEvent]) -> Option<(u64, EntityId, u64, usize)> {
    events.iter().enumerate().find_map(|(i, e)| match e {
        CoreEvent::Presentation {
            tick,
            change: PresentationChange::FadeOut { entity, hold_ticks },
        } => Some((tick.0, *entity, *hold_ticks, i)),
        _ => None,
    })
}

fn destroyed_of(events: &[CoreEvent], id: EntityId) -> Option<(u64, usize)> {
    events.iter().enumerate().find_map(|(i, e)| match e {
        CoreEvent::EntityDestroyed { tick, entity } if *entity == id => Some((tick.0, i)),
        _ => None,
    })
}

#[test]
fn a_fading_destroy_announces_the_fade_just_before_the_removal() {
    let m = module_with(destroy(1.0, 0, 0.5));
    let mut w = load(&m).world;
    let id = by_tag(&w, "SYN_CREATURE");
    let events = run_events(&mut w, 120);
    let (ft, fe, hold, fi) = fade_of(&events).expect("a FadeOut");
    let (dt, di) = destroyed_of(&events, id).expect("destroyed");
    assert_eq!(fe, id);
    assert_eq!(hold, 30, "fDelayUntilFade 0.5 s at 60 Hz");
    assert_eq!(ft, dt, "same tick");
    assert!(fi < di, "FadeOut comes before EntityDestroyed");
    assert_eq!(fi + 1, di);
}

#[test]
fn bnofade_true_gives_no_fade_out() {
    let m = module_with(destroy(1.0, 1, 0.5));
    let mut w = load(&m).world;
    let id = by_tag(&w, "SYN_CREATURE");
    let events = run_events(&mut w, 120);
    assert!(fade_of(&events).is_none());
    assert!(destroyed_of(&events, id).is_some());
}

#[test]
fn the_delay_alone_times_the_removal_whether_or_not_it_fades() {
    let tick_of = |no_fade: i32, until: f32| {
        let m = module_with(destroy(1.0, no_fade, until));
        let mut w = load(&m).world;
        let id = by_tag(&w, "SYN_CREATURE");
        destroyed_of(&run_events(&mut w, 200), id)
            .expect("destroyed")
            .0
    };
    let plain = tick_of(1, 0.0);
    assert_eq!(tick_of(0, 0.0), plain);
    assert_eq!(
        tick_of(0, 2.0),
        plain,
        "fDelayUntilFade does not delay the removal"
    );
    // A negative or non-finite hold counts as none.
    let m = module_with(destroy(1.0, 0, -3.0));
    let mut w = load(&m).world;
    assert_eq!(fade_of(&run_events(&mut w, 120)).unwrap().2, 0);
}

fn manager_of(m: &TestModule) -> ResourceManager {
    m.manager()
}

fn info() -> SaveInfo {
    SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    }
}

fn restore(m: &TestModule, bytes: &[u8]) -> World {
    let save = NativeSave::parse(bytes).expect("parses");
    let mut manager = manager_of(m);
    restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect("restores")
    .world
}

#[test]
fn a_pending_fading_destroy_survives_a_save_and_restore() {
    let m = module_with(destroy(2.0, 0, 0.5));
    let mut straight = load(&m).world;
    run_events(&mut straight, 30);
    let pending = straight.scripts().unwrap().queue.values().any(|j| {
        matches!(
            j,
            Job::Destroy {
                fade: true,
                hold_ticks: 30,
                ..
            }
        )
    });
    assert!(pending, "the job carries the fade and the hold");
    let bytes = save_world(&straight, &info()).unwrap().to_bytes().unwrap();
    let mut restored = restore(&m, &bytes);
    let again = save_world(&restored, &info()).unwrap().to_bytes().unwrap();
    assert_eq!(
        without_debug(&bytes),
        without_debug(&again),
        "re-saving gives the same bytes"
    );
    let id = by_tag(&straight, "SYN_CREATURE");
    let a = run_events(&mut straight, 200);
    let b = run_events(&mut restored, 200);
    assert_eq!(fade_of(&a), fade_of(&b));
    assert!(fade_of(&b).is_some());
    assert_eq!(destroyed_of(&a, id), destroyed_of(&b, id));
    assert_eq!(
        determinism_hash(&a, &straight.snapshot()).unwrap(),
        determinism_hash(&b, &restored.snapshot()).unwrap()
    );
}

#[test]
fn a_job_saved_before_the_fade_fields_loads_as_no_fade_and_saves_the_same() {
    let id = EntityId::new(3, 0);
    // The shape an old save holds: no `fade`, no `hold_ticks`.
    let old = r#"{"Destroy":{"entity":{"index":3,"generation":0}}}"#.to_owned();
    let job: Job = serde_json::from_str(&old).unwrap();
    assert_eq!(job, Job::destroy(id));
    assert_eq!(serde_json::to_string(&job).unwrap(), old);
    // A plain destroy writes neither field; a fading one writes both.
    let fading = Job::Destroy {
        entity: id,
        fade: true,
        hold_ticks: 7,
    };
    let text = serde_json::to_string(&fading).unwrap();
    assert!(text.contains("fade") && text.contains("hold_ticks"));
    assert_eq!(serde_json::from_str::<Job>(&text).unwrap(), fading);
}
