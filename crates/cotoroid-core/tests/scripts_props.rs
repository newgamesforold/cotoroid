// SPDX-License-Identifier: GPL-3.0-or-later

//! Property tests: random synthetic scripts on random hooks (locks
//! included), with random command batches (moves, steers, rejections),
//! never panic, give exactly one result per command and are deterministic
//! (ADR-0012, ADR-0013, ADR-0014).

use crate::scripts_common;

use cotoroid_core::determinism_hash;
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_protocol::{
    Command, CommandId, CoreCommand, CoreEvent, EntityId, Facing, Gait, Position,
};
use proptest::prelude::*;
use scripts_common::{E, St, TestModule, act, call, d, print, s, tag};

fn object() -> impl Strategy<Value = E> {
    prop_oneof![
        Just(E::SelfObj),
        Just(E::Invalid),
        Just(tag("SYN_CREATURE")),
        Just(tag("syn_plc")),
        Just(tag("SYN_TRIG")),
        Just(tag("nobody")),
        Just(call("GetFirstPC", vec![])),
        Just(call("GetModule", vec![])),
        Just(call("GetArea", vec![E::SelfObj])),
        Just(call("GetEnteringObject", vec![])),
        Just(call("GetNearestObjectByTag", vec![s("SYN_PLC")])),
    ]
}

fn float() -> impl Strategy<Value = E> {
    prop_oneof![
        (-2.0f32..4.0).prop_map(E::F),
        Just(E::F(f32::NAN)),
        Just(E::F(f32::INFINITY)),
        Just(E::F(0.0)),
    ]
}

fn animation_id() -> impl Strategy<Value = E> {
    prop_oneof![
        (0i32..34).prop_map(E::I),
        (100i32..122).prop_map(E::I),
        (198i32..216).prop_map(E::I),
        any::<i32>().prop_map(E::I),
    ]
}

fn leaf() -> impl Strategy<Value = St> {
    prop_oneof![
        Just(print("p")),
        (object(), -3i32..100, 0i32..2)
            .prop_map(|(o, i, v)| d("SetLocalBoolean", vec![o, E::I(i), E::I(v)])),
        (object(), -2i32..10, any::<i32>())
            .prop_map(|(o, i, v)| d("SetLocalNumber", vec![o, E::I(i), E::I(v)])),
        (prop_oneof![Just("syn_num"), Just("nope")], any::<i32>())
            .prop_map(|(n, v)| d("SetGlobalNumber", vec![s(n), E::I(v)])),
        float().prop_map(|f| d("ActionWait", vec![f])),
        (object(), float()).prop_map(|(o, f)| d("ActionMoveToObject", vec![o, E::I(0), f])),
        Just(d("ClearAllActions", vec![])),
        (object(), -1i32..5).prop_map(|(o, n)| d(
            "SignalEvent",
            vec![o, call("EventUserDefined", vec![E::I(n)])]
        )),
        (object(), float()).prop_map(|(o, f)| d("DestroyObject", vec![o, f])),
        object().prop_map(|o| d("JumpToObject", vec![o])),
        object().prop_map(|o| d("ActionJumpToObject", vec![o])),
        float().prop_map(|f| d("SetFacing", vec![f])),
        (0i32..2, object()).prop_map(|(v, o)| d("SetCommandable", vec![E::I(v), o])),
        Just(d("TestNotImplemented", vec![E::I(1)])),
        object().prop_map(|o| d("JumpToLocation", vec![call("GetLocation", vec![o])])),
        object().prop_map(|o| d("SetFacingPoint", vec![call("GetPosition", vec![o])])),
        // World-free routines answered by the core's host, and animations.
        any::<i32>().prop_map(|n| d(
            "PrintString",
            vec![call("IntToString", vec![call("Random", vec![E::I(n)])])]
        )),
        Just(d(
            "PrintInteger",
            vec![call("GetStringLength", vec![s("abc")])]
        )),
        Just(d("EffectDeath", vec![])),
        (animation_id(), float(), float())
            .prop_map(|(a, sp, du)| d("ActionPlayAnimation", vec![a, sp, du])),
        (animation_id(), float(), float())
            .prop_map(|(a, sp, du)| d("PlayAnimation", vec![a, sp, du])),
        // Control authority (ADR-0014).
        float().prop_map(|f| d("NoClicksFor", vec![f])),
        (0i32..3).prop_map(|v| d("SetPlayerRestrictMode", vec![E::I(v)])),
        Just(d(
            "PrintString",
            vec![call(
                "IntToString",
                vec![call("GetPlayerRestrictMode", vec![E::Invalid])]
            )]
        )),
    ]
}

fn stmt() -> impl Strategy<Value = St> {
    leaf().prop_recursive(2, 24, 4, |inner| {
        let body = proptest::collection::vec(inner.clone(), 0..4);
        prop_oneof![
            (float(), body.clone()).prop_map(|(f, b)| d("DelayCommand", vec![f, act(b)])),
            (object(), body.clone()).prop_map(|(o, b)| d("AssignCommand", vec![o, act(b)])),
            body.clone()
                .prop_map(|b| d("ActionDoCommand", vec![act(b)])),
            (object(), body.clone(), body).prop_map(|(o, a, b)| St::If(
                call("GetIsObjectValid", vec![o]),
                a,
                b
            )),
        ]
    })
}

fn script() -> impl Strategy<Value = Vec<St>> {
    proptest::collection::vec(stmt(), 0..6)
}

fn body() -> impl Strategy<Value = CoreCommand> {
    prop_oneof![
        (0u32..3, -1_000i64..13_000, -1_000i64..5_000).prop_map(|(e, x, y)| {
            CoreCommand::MoveIntent {
                entity: EntityId::new(e, 0),
                target: Position::new(x, y, 0),
            }
        }),
        (0u32..3, any::<u16>(), 0usize..3).prop_map(|(e, h, g)| CoreCommand::Steer {
            actor: EntityId::new(if e == 2 { 99 } else { e }, 0),
            heading: Facing(h),
            gait: [Gait::Stop, Gait::Walk, Gait::Run][g],
        }),
        Just(CoreCommand::Wait),
    ]
}

/// Random command batches: moves and steers for the player, a creature and
/// a ghost, waits; several per tick (so steers supersede).
fn commands() -> impl Strategy<Value = Vec<(u64, CoreCommand)>> {
    proptest::collection::vec((1u64..300, body()), 0..12)
}

fn hash_of(m: &TestModule, mode: ScriptMode, ticks: u64, cmds: &[(u64, CoreCommand)]) -> String {
    let mut loaded = m.load_with(ScriptConfig {
        mode,
        script_instructions: 20_000,
        // A drawn script may signal itself with no delay; the hop limit puts
        // each chain off after a few runs a tick (scripts_world,
        // `an_endless_zero_delay_loop_...`), so the budget is not what ends it.
        tick_instructions: 50_000,
        ..ScriptConfig::default()
    });
    let mut events = Vec::new();
    for tick in 1..=ticks {
        let c: Vec<Command> = cmds
            .iter()
            .filter(|(t, _)| *t == tick)
            .enumerate()
            .map(|(i, (_, c))| Command::new(CommandId(tick * 16 + i as u64), c.clone()))
            .collect();
        let (e, _) = loaded.world.step(&c);
        // Exactly one result per command, in submission order, first.
        let ids: Vec<CommandId> = e
            .iter()
            .filter_map(|ev| match ev {
                CoreEvent::CommandResult { id, .. } => Some(*id),
                _ => None,
            })
            .collect();
        assert_eq!(ids, c.iter().map(|x| x.id).collect::<Vec<_>>());
        assert!(
            e.iter()
                .take(c.len())
                .all(|ev| matches!(ev, CoreEvent::CommandResult { .. }))
        );
        events.extend(e);
    }
    determinism_hash(&events, &loaded.world.snapshot()).expect("hash")
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn random_scripts_never_panic_and_are_deterministic(
        load in script(),
        heartbeat in script(),
        user in script(),
        enter in script(),
        cmds in commands(),
        strict in any::<bool>(),
    ) {
        let mut m = TestModule::new();
        m.script("p_load", load)
            .script("p_hb", heartbeat)
            .script("p_ud", user)
            .script("p_enter", enter)
            .on_module_load("p_load")
            .hook("syn_c.utc", "ScriptHeartbeat", "p_hb")
            .hook("syn_c.utc", "ScriptUserDefine", "p_ud")
            .hook("syn_p.utp", "OnUserDefined", "p_ud")
            .hook("syn_t.utt", "ScriptOnEnter", "p_enter")
            .hook("module.ifo", "Mod_OnHeartbeat", "p_hb");
        let mode = if strict { ScriptMode::Strict } else { ScriptMode::Fallback };
        let a = hash_of(&m, mode, 800, &cmds);
        let b = hash_of(&m, mode, 800, &cmds);
        prop_assert_eq!(a, b);
    }
}
