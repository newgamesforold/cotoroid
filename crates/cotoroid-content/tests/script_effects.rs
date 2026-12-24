// SPDX-License-Identifier: GPL-3.0-or-later

//! Static script effects on hand-assembled scripts: constants pushed before
//! a call, copies through local variables, joins, parameters resolved across
//! call sites, script globals, stored-state blocks, objects found by tag,
//! dynamic arguments, and the compiler's never-taken `||` jump.

#![allow(clippy::unwrap_used)]

mod common;

use common::{
    A, act, add_journal, asm, ci, co, cpdown, cptop, cs, exec_script, get_global, movsp, op,
    registry, script, set_global, start_module,
};
use cotoroid_content::script_effects::{
    ArgStatus, ArgValue, Cmp, Const, DynReason, EffectKind, EffectTable, ScriptEffects, analyze,
};
use cotoroid_formats::ncs::{Ncs, Opcode, Operands};
use cotoroid_ncs::ActionRegistry;
use proptest::prelude::*;

fn fx(reg: &ActionRegistry, ncs: &Ncs) -> ScriptEffects {
    analyze(ncs, reg, &EffectTable::from_registry(reg))
}

fn s(v: &str) -> Const {
    Const::Str(v.to_owned())
}

#[test]
fn constants_pushed_before_the_call_are_recovered() {
    let reg = registry();
    let n = script(&set_global(&reg, "g_x", 5));
    let r = fx(&reg, &n);
    assert_eq!(r.effects.len(), 1);
    let e = &r.effects[0];
    assert_eq!(e.kind, EffectKind::GlobalWrite);
    assert_eq!(e.routine, "SetGlobalNumber");
    assert_eq!(
        e.args,
        vec![ArgValue::Const(s("g_x")), ArgValue::Const(Const::Int(5))]
    );
    assert!(e.fully_constant());
    assert_eq!(e.status(), ArgStatus::Constant);
    assert_eq!(r.stats.opaque_subroutines, 0);
}

#[test]
fn a_local_variable_assigned_a_constant_is_followed() {
    let reg = registry();
    let mut body = vec![
        op(Opcode::RsAddS),
        cs("g_loc"),
        cpdown(-8),
        movsp(-4),
        ci(7),
        cptop(-8),
        act(&reg, "SetGlobalNumber", 2),
    ];
    body.push(movsp(-4));
    let r = fx(&reg, &script(&body));
    assert_eq!(
        r.effects[0].args,
        vec![ArgValue::Const(s("g_loc")), ArgValue::Const(Const::Int(7))]
    );
}

fn branch(a: &str, b: &str) -> Vec<A> {
    let reg = registry();
    vec![
        op(Opcode::RsAddS),
        ci(1),
        A::Jump(Opcode::Jz, "else"),
        cs(a),
        cpdown(-8),
        movsp(-4),
        A::Jump(Opcode::Jmp, "end"),
        A::Label("else"),
        cs(b),
        cpdown(-8),
        movsp(-4),
        A::Label("end"),
        ci(1),
        cptop(-8),
        act(&reg, "SetGlobalNumber", 2),
        movsp(-4),
    ]
}

#[test]
fn a_join_of_two_constants_is_a_constant_set() {
    let reg = registry();
    let r = fx(&reg, &script(&branch("g_a", "g_b")));
    let e = &r.effects[0];
    assert_eq!(e.args[0], ArgValue::OneOf(vec![s("g_a"), s("g_b")]));
    assert_eq!(e.status(), ArgStatus::ConstantSet);
    assert!(e.fully_known() && !e.fully_constant());
    // The same value on both paths stays a single constant.
    let r = fx(&reg, &script(&branch("g_same", "g_same")));
    assert_eq!(r.effects[0].args[0], ArgValue::Const(s("g_same")));
}

#[test]
fn a_loop_header_forgets_values() {
    let reg = registry();
    let body = vec![
        op(Opcode::RsAddS),
        cs("g_l"),
        cpdown(-8),
        movsp(-4),
        A::Label("top"),
        ci(1),
        A::Jump(Opcode::Jz, "done"),
        ci(1),
        cptop(-8),
        act(&reg, "SetGlobalNumber", 2),
        A::Jump(Opcode::Jmp, "top"),
        A::Label("done"),
    ];
    let r = fx(&reg, &script(&body));
    assert_eq!(
        r.effects[0].args[0],
        ArgValue::Dynamic(DynReason::Unresolved)
    );
    assert_eq!(r.effects[0].args[1], ArgValue::Const(Const::Int(1)));
    assert_eq!(r.effects[0].status(), ArgStatus::Partial);
    assert_eq!(r.effects[0].key_status(), ArgStatus::Dynamic);
}

/// `void helper(string name, int v) { SetGlobalNumber(name, v); }` called
/// with the given `(name, value)` pairs.
fn with_helper(reg: &ActionRegistry, calls: &[(&str, i32)]) -> Ncs {
    let mut items = vec![
        A::Jump(Opcode::Jsr, "main"),
        op(Opcode::Retn),
        A::Label("main"),
    ];
    for (name, v) in calls {
        items.extend([ci(*v), cs(name), A::Jump(Opcode::Jsr, "helper")]);
    }
    items.push(op(Opcode::Retn));
    items.extend([
        A::Label("helper"),
        cptop(-8),
        cptop(-8),
        act(reg, "SetGlobalNumber", 2),
        movsp(-8),
        op(Opcode::Retn),
    ]);
    asm(&items)
}

#[test]
fn parameters_are_resolved_across_call_sites() {
    let reg = registry();
    let one = fx(&reg, &with_helper(&reg, &[("g_p1", 1)]));
    assert_eq!(
        one.effects[0].args,
        vec![ArgValue::Const(s("g_p1")), ArgValue::Const(Const::Int(1))]
    );
    let two = fx(&reg, &with_helper(&reg, &[("g_p1", 1), ("g_p2", 2)]));
    assert_eq!(
        two.effects[0].args,
        vec![
            ArgValue::OneOf(vec![s("g_p1"), s("g_p2")]),
            ArgValue::OneOf(vec![Const::Int(1), Const::Int(2)])
        ]
    );
    assert_eq!(two.stats.opaque_subroutines, 0);
}

#[test]
fn a_parameter_with_one_dynamic_caller_is_partial() {
    let reg = registry();
    let mut items = vec![
        A::Jump(Opcode::Jsr, "main"),
        op(Opcode::Retn),
        A::Label("main"),
    ];
    // helper("g_known", 1) and helper(GetTag(self), 2)
    items.extend([ci(1), cs("g_known"), A::Jump(Opcode::Jsr, "helper")]);
    items.extend([
        ci(2),
        co(0),
        act(&reg, "GetTag", 1),
        A::Jump(Opcode::Jsr, "helper"),
        op(Opcode::Retn),
        A::Label("helper"),
        cptop(-8),
        cptop(-8),
        act(&reg, "SetGlobalNumber", 2),
        movsp(-8),
        op(Opcode::Retn),
    ]);
    let r = fx(&reg, &asm(&items));
    let e = &r.effects[0];
    assert_eq!(
        e.args[0],
        ArgValue::Partial(vec![s("g_known")], DynReason::EngineCall)
    );
    assert_eq!(e.status(), ArgStatus::Partial);
    assert_eq!(e.key_status(), ArgStatus::Partial);
}

#[test]
fn script_globals_that_are_never_assigned_are_constants() {
    let reg = registry();
    // _global: push the global, SAVEBP, call main, RESTOREBP, pop it.
    let build = |assign: bool| {
        let mut items = vec![
            A::Jump(Opcode::Jsr, "global"),
            op(Opcode::Retn),
            A::Label("global"),
            cs("g_glob"),
            op(Opcode::SaveBp),
            A::Jump(Opcode::Jsr, "main"),
            op(Opcode::RestoreBp),
            movsp(-4),
            op(Opcode::Retn),
            A::Label("main"),
        ];
        if assign {
            items.extend([
                cs("g_other"),
                A::Op(
                    Opcode::CpDownBp,
                    Operands::Stack {
                        offset: -4,
                        size: 4,
                    },
                ),
                movsp(-4),
            ]);
        }
        items.extend([
            ci(3),
            A::Op(
                Opcode::CpTopBp,
                Operands::Stack {
                    offset: -4,
                    size: 4,
                },
            ),
            act(&reg, "SetGlobalNumber", 2),
            op(Opcode::Retn),
        ]);
        asm(&items)
    };
    let r = fx(&reg, &build(false));
    assert_eq!(r.effects[0].args[0], ArgValue::Const(s("g_glob")));
    let r = fx(&reg, &build(true));
    assert_eq!(
        r.effects[0].args[0],
        ArgValue::Dynamic(DynReason::GlobalVariable)
    );
}

#[test]
fn a_stored_state_block_sees_the_stack_it_was_created_with() {
    let reg = registry();
    // string s = "g_d"; DelayCommand(1.0, SetGlobalNumber(s, 1));
    let body = vec![
        op(Opcode::RsAddS),
        cs("g_d"),
        cpdown(-8),
        movsp(-4),
        A::Op(Opcode::StoreState, Operands::StoreState { bp: 0, sp: 4 }),
        A::Jump(Opcode::Jmp, "over"),
        ci(1),
        cptop(-8),
        act(&reg, "SetGlobalNumber", 2),
        op(Opcode::Retn),
        A::Label("over"),
        common::cf(1.0),
        act(&reg, "DelayCommand", 2),
    ];
    let r = fx(&reg, &script(&body));
    assert_eq!(r.effects.len(), 1);
    assert_eq!(
        r.effects[0].args,
        vec![ArgValue::Const(s("g_d")), ArgValue::Const(Const::Int(1))]
    );
    assert_eq!(r.stats.opaque_subroutines, 0);
}

#[test]
fn objects_found_by_tag_and_the_module_object_are_named() {
    let reg = registry();
    // SetLocalNumber(GetObjectByTag("npc_a", 0), 3, 7)
    let body = vec![
        ci(7),
        ci(3),
        ci(0),
        cs("npc_a"),
        act(&reg, "GetObjectByTag", 2),
        act(&reg, "SetLocalNumber", 3),
        // GetLocalNumber(GetModule(), 4)
        ci(4),
        act(&reg, "GetModule", 0),
        act(&reg, "GetLocalNumber", 2),
        movsp(-4),
    ];
    let r = fx(&reg, &script(&body));
    assert_eq!(r.effects.len(), 2);
    assert_eq!(
        r.effects[0].args,
        vec![
            ArgValue::Const(Const::ObjectTag("npc_a".into())),
            ArgValue::Const(Const::Int(3)),
            ArgValue::Const(Const::Int(7))
        ]
    );
    assert_eq!(
        r.effects[1].args,
        vec![
            ArgValue::Const(Const::Module),
            ArgValue::Const(Const::Int(4))
        ]
    );
}

#[test]
fn dynamic_arguments_are_recorded_with_a_reason() {
    let reg = registry();
    // SetGlobalNumber("g_r", Random(5)); SetGlobalNumber("g_c", Random(5) + 1);
    // SetGlobalNumber("g_" + "x", 1);
    let body = vec![
        ci(5),
        act(&reg, "Random", 1),
        cs("g_r"),
        act(&reg, "SetGlobalNumber", 2),
        ci(1),
        ci(5),
        act(&reg, "Random", 1),
        op(Opcode::AddII),
        cs("g_c"),
        act(&reg, "SetGlobalNumber", 2),
        ci(1),
        cs("g_"),
        cs("x"),
        op(Opcode::AddSS),
        act(&reg, "SetGlobalNumber", 2),
    ];
    let r = fx(&reg, &script(&body));
    assert_eq!(
        r.effects[0].args,
        vec![
            ArgValue::Const(s("g_r")),
            ArgValue::Dynamic(DynReason::EngineCall)
        ]
    );
    assert_eq!(r.effects[0].status(), ArgStatus::Partial);
    // Only the value is dynamic: the key argument (the name) is constant.
    assert_eq!(r.effects[0].key_status(), ArgStatus::Constant);
    assert_eq!(r.effects[1].args[1], ArgValue::Dynamic(DynReason::Computed));
    assert_eq!(r.effects[2].args[0], ArgValue::Const(s("g_x")));
}

#[test]
fn omitted_trailing_arguments_take_the_prototype_default() {
    let reg = registry();
    // StartNewModule("mod_x") with the waypoint omitted.
    let body = vec![cs("mod_x"), act(&reg, "StartNewModule", 1)];
    let r = fx(&reg, &script(&body));
    assert_eq!(
        r.effects[0].args,
        vec![ArgValue::Const(s("mod_x")), ArgValue::Const(s(""))]
    );
    // Journal call with two arguments (the third has a default).
    let r = fx(&reg, &script(&add_journal(&reg, "q", 3)));
    assert_eq!(r.effects[0].kind, EffectKind::JournalAdd);
    assert_eq!(r.effects[0].args.len(), 2);
}

#[test]
fn comparisons_with_a_global_read_are_annotated() {
    let reg = registry();
    let mut body = vec![
        cs("g_c"),
        act(&reg, "GetGlobalNumber", 1),
        ci(3),
        op(Opcode::EqualII),
        movsp(-4),
    ];
    // 2 < GetGlobalNumber("g_d")  means  g_d > 2
    body.extend([
        ci(2),
        cs("g_d"),
        act(&reg, "GetGlobalNumber", 1),
        op(Opcode::LtII),
        movsp(-4),
    ]);
    let r = fx(&reg, &script(&body));
    assert_eq!(r.effects[0].compares, vec![(Cmp::Eq, 3)]);
    assert_eq!(r.effects[1].compares, vec![(Cmp::Gt, 2)]);
}

#[test]
fn the_tag_of_the_item_in_a_slot_is_linked_to_the_literals_it_is_compared_with() {
    let reg = registry();
    // GetTag(GetItemInSlot(1, GetFirstPC())) == "Wear_Me"
    let mut body = vec![
        act(&reg, "GetFirstPC", 0),
        ci(1),
        act(&reg, "GetItemInSlot", 2),
        act(&reg, "GetTag", 1),
        cs("Wear_Me"),
        op(Opcode::EqualSS),
        movsp(-4),
    ];
    // "Other" == GetTag(GetItemInSlot(10, GetFirstPC()))  (operands swapped)
    body.extend([
        cs("Other"),
        act(&reg, "GetFirstPC", 0),
        ci(10),
        act(&reg, "GetItemInSlot", 2),
        act(&reg, "GetTag", 1),
        op(Opcode::EqualSS),
        movsp(-4),
    ]);
    // A literal that is only mentioned, and a tag of something else.
    body.extend([
        cs("not_compared"),
        movsp(-4),
        cs("npc_a"),
        act(&reg, "GetObjectByTag", 1),
        act(&reg, "GetTag", 1),
        cs("npc_b"),
        op(Opcode::EqualSS),
        movsp(-4),
    ]);
    let r = fx(&reg, &script(&body));
    let reads: Vec<_> = r
        .effects
        .iter()
        .filter(|e| e.kind == EffectKind::ItemInSlot)
        .collect();
    assert_eq!(reads.len(), 2);
    assert_eq!(reads[0].args, vec![ArgValue::Const(Const::Int(1))]);
    assert_eq!(reads[0].tags, vec!["wear_me".to_owned()]);
    assert_eq!(reads[1].args, vec![ArgValue::Const(Const::Int(10))]);
    assert_eq!(reads[1].tags, vec!["other".to_owned()]);
}

#[test]
fn a_held_item_is_found_by_its_tag_argument() {
    let reg = registry();
    // GetItemPossessedBy(GetFirstPC(), "Papers")
    let body = vec![
        cs("Papers"),
        act(&reg, "GetFirstPC", 0),
        act(&reg, "GetItemPossessedBy", 2),
        movsp(-4),
    ];
    let r = fx(&reg, &script(&body));
    assert_eq!(r.effects.len(), 1);
    assert_eq!(r.effects[0].kind, EffectKind::ItemHeld);
    assert_eq!(r.effects[0].args, vec![ArgValue::Const(s("Papers"))]);
}

#[test]
fn the_compilers_never_taken_or_jump_does_not_lose_the_stack() {
    let reg = registry();
    // int a = 1; if (a == 0 || a == 1) {...}; then SetGlobalNumber("g_q", 1).
    // The second JZ of the `||` pattern jumps to a join that is also reached
    // with one more cell: a conflict of depths of which the first arrival wins.
    let mut body = vec![
        op(Opcode::RsAddI),
        ci(1),
        cpdown(-8),
        movsp(-4),
        cptop(-4),
        ci(0),
        op(Opcode::EqualII),
        cptop(-4),
        A::Jump(Opcode::Jz, "eval_b"),
        cptop(-4),
        A::Jump(Opcode::Jz, "join"),
        A::Label("eval_b"),
        cptop(-8),
        ci(1),
        op(Opcode::EqualII),
        A::Label("join"),
        op(Opcode::LogOrII),
        movsp(-8),
    ];
    body.extend(set_global(&reg, "g_q", 1));
    let r = fx(&reg, &script(&body));
    assert!(r.stats.depth_conflicts >= 1);
    assert_eq!(r.stats.opaque_subroutines, 0);
    assert_eq!(
        r.effects[0].args,
        vec![ArgValue::Const(s("g_q")), ArgValue::Const(Const::Int(1))]
    );
}

#[test]
fn an_unknown_routine_id_loses_the_depth_but_not_the_run() {
    let reg = registry();
    let body = vec![
        A::Op(
            Opcode::Action,
            Operands::Action {
                routine: 9999,
                arg_count: 0,
            },
        ),
        ci(1),
        cs("g_after"),
        act(&reg, "SetGlobalNumber", 2),
    ];
    let r = fx(&reg, &script(&body));
    assert_eq!(r.effects.len(), 1);
    assert_eq!(r.effects[0].status(), ArgStatus::Dynamic);
    // The subroutine with the unknown id, and the start-up code that calls it.
    assert_eq!(r.stats.opaque_subroutines, 2);
    assert_eq!(r.stats.opaque_reasons.get("unknown-instruction"), Some(&1));
    assert_eq!(r.stats.opaque_reasons.get("callee-opaque"), Some(&1));
}

#[test]
fn execute_script_and_journal_and_start_module_sites_are_found_by_name() {
    let reg = registry();
    let mut body = Vec::new();
    body.extend(exec_script(&reg, "scr_next"));
    body.extend(add_journal(&reg, "q_a", 2));
    body.extend(start_module(&reg, "mod_z", "wp_z"));
    body.extend(get_global(&reg, "g_q"));
    let r = fx(&reg, &script(&body));
    let kinds: Vec<EffectKind> = r.effects.iter().map(|e| e.kind).collect();
    assert_eq!(
        kinds,
        vec![
            EffectKind::ExecuteScript,
            EffectKind::JournalAdd,
            EffectKind::StartModule,
            EffectKind::GlobalRead
        ]
    );
    assert!(r.effects.iter().all(|e| e.fully_constant()));
}

fn small_op() -> impl Strategy<Value = (u8, i32)> {
    (0u8..16, -8i32..8)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    /// Whatever well-formed instructions are strung together, the analysis
    /// does not panic, is deterministic and reports sites in order.
    #[test]
    fn analysis_never_panics_and_is_deterministic(
        ops in proptest::collection::vec(small_op(), 0..60),
        jump_to in proptest::collection::vec(0usize..60, 0..8),
    ) {
        let reg = registry();
        let names = ["SetGlobalNumber", "GetGlobalNumber", "AddJournalQuestEntry", "StartNewModule",
                     "ExecuteScript", "GetObjectByTag", "SetLocalNumber", "Random"];
        let labels: [&'static str; 8] = ["l0", "l1", "l2", "l3", "l4", "l5", "l6", "l7"];
        let mut items = vec![A::Jump(Opcode::Jsr, "main"), op(Opcode::Retn), A::Label("main")];
        for (i, (kind, v)) in ops.iter().enumerate() {
            if i % 8 == 0 {
                items.push(A::Label(labels[(i / 8) % 8]));
            }
            items.push(match kind {
                0 => ci(*v),
                1 => cs("s"),
                2 => co(*v),
                3 => cptop(i32::from(*v as i8) * 4),
                4 => cpdown(i32::from(*v as i8) * 4),
                5 => movsp(-(v.abs() % 4) * 4),
                6 => act(&reg, names[v.unsigned_abs() as usize % names.len()], (v.unsigned_abs() % 4) as u8),
                7 => op(Opcode::AddII),
                8 => op(Opcode::EqualII),
                9 => op(Opcode::RsAddI),
                10 => A::Op(Opcode::StoreState, Operands::StoreState { bp: 0, sp: 4 }),
                11 => A::Jump(Opcode::Jz, labels[jump_to.get(i % 8).copied().unwrap_or(0) % 8]),
                12 => A::Jump(Opcode::Jsr, labels[jump_to.get(i % 8).copied().unwrap_or(0) % 8]),
                13 => op(Opcode::Retn),
                14 => A::Jump(Opcode::Jmp, labels[jump_to.get(i % 8).copied().unwrap_or(0) % 8]),
                _ => op(Opcode::Nop),
            });
        }
        // Every label must exist: place any not yet placed at the end.
        let placed: Vec<&str> = items.iter().filter_map(|a| if let A::Label(l) = a { Some(*l) } else { None }).collect();
        for l in labels {
            if !placed.contains(&l) {
                items.push(A::Label(l));
            }
        }
        items.push(op(Opcode::Retn));
        let n = asm(&items);
        let a = fx(&reg, &n);
        let b = fx(&reg, &n);
        prop_assert_eq!(&a, &b);
        prop_assert!(a.effects.windows(2).all(|w| w[0].offset <= w[1].offset));
    }
}

#[test]
fn an_attack_order_is_an_effect() {
    let reg = registry();
    // ActionAttack(GetFirstPC(), 0)
    let body = vec![
        ci(0),
        act(&reg, "GetFirstPC", 0),
        act(&reg, "ActionAttack", 2),
    ];
    let r = fx(&reg, &script(&body));
    assert_eq!(r.effects.len(), 1);
    assert_eq!(r.effects[0].kind, EffectKind::Attack);
    assert_eq!(r.effects[0].routine, "ActionAttack");
}
