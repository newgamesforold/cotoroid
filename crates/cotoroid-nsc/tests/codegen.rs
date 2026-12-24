// SPDX-License-Identifier: GPL-3.0-or-later
//! Instruction shapes of the generated code, one construct per test.
//!
//! The expected listings re-express, on synthetic scripts, the conventions observed in NCS
//! files produced by the original compiler (nwnnsscomp). No game script is reproduced here.

mod support;

use cotoroid_formats::ncs::Opcode as O;
use support::{
    Item, action, cf, ci, co, cs, destruct, expect, label, movsp, n, off, sp, store_state, to,
};

/// `JSR main; RETN` then `main:`.
fn main_prologue() -> Vec<Item> {
    vec![to(O::Jsr, "main"), n(O::Retn).into(), label("main")]
}

/// `RSADDI; JSR sc; RETN` then `sc:`.
fn cond_prologue() -> Vec<Item> {
    vec![
        n(O::RsAddI).into(),
        to(O::Jsr, "main"),
        n(O::Retn).into(),
        label("main"),
    ]
}

fn with(mut head: Vec<Item>, body: Vec<Item>) -> Vec<Item> {
    head.extend(body);
    head
}

#[test]
fn engine_call_pushes_arguments_last_first_and_object_self_is_zero() {
    expect(
        "void main() { SynTake(\"hi\", OBJECT_SELF); }",
        with(
            main_prologue(),
            vec![
                co(0).into(),
                cs("hi").into(),
                action(support::rid::TAKE, 2).into(),
                n(O::Retn).into(),
            ],
        ),
    );
}

#[test]
fn engine_defaults_are_inlined_constants() {
    // SynPick(int, int = 7, int = SYN_MINUS); SynTake(string, object = OBJECT_INVALID).
    expect(
        "void main() { SynPick(1); SynTake(\"\"); }",
        with(
            main_prologue(),
            vec![
                ci(-5).into(),
                ci(7).into(),
                ci(1).into(),
                action(support::rid::PICK, 3).into(),
                movsp(-4).into(),
                co(1).into(),
                cs("").into(),
                action(support::rid::TAKE, 2).into(),
                n(O::Retn).into(),
            ],
        ),
    );
}

#[test]
fn starting_conditional_return_leaves_dead_cleanup_after_its_jump() {
    expect(
        "int StartingConditional() { return FALSE; }",
        with(
            cond_prologue(),
            vec![
                ci(0).into(),
                sp(O::CpDownSp, -8, 4).into(),
                movsp(-4).into(),
                to(O::Jmp, "exit"),
                movsp(-4).into(),
                label("exit"),
                n(O::Retn).into(),
            ],
        ),
    );
}

#[test]
fn locals_reserve_then_copy_down_and_block_end_drops_them() {
    expect(
        "void main() { object o; int n = 3; n = SynAdd(n, 1); }",
        with(
            main_prologue(),
            vec![
                n(O::RsAddO).into(),
                n(O::RsAddI).into(),
                ci(3).into(),
                sp(O::CpDownSp, -8, 4).into(),
                movsp(-4).into(),
                ci(1).into(),
                sp(O::CpTopSp, -8, 4).into(),
                action(support::rid::ADD, 2).into(),
                sp(O::CpDownSp, -8, 4).into(),
                movsp(-4).into(),
                movsp(-8).into(),
                n(O::Retn).into(),
            ],
        ),
    );
}

#[test]
fn unary_minus_is_not_folded_in_a_body() {
    expect(
        "void main() { int n = -2; }",
        with(
            main_prologue(),
            vec![
                n(O::RsAddI).into(),
                ci(2).into(),
                n(O::NegI).into(),
                sp(O::CpDownSp, -8, 4).into(),
                movsp(-4).into(),
                movsp(-4).into(),
                n(O::Retn).into(),
            ],
        ),
    );
}

#[test]
fn action_argument_is_a_deferred_block() {
    expect(
        "void main() { int k = 1; SynLater(2.0, SynNoop()); }",
        with(
            main_prologue(),
            vec![
                n(O::RsAddI).into(),
                ci(1).into(),
                sp(O::CpDownSp, -8, 4).into(),
                movsp(-4).into(),
                store_state(0, 4).into(),
                to(O::Jmp, "after"),
                action(support::rid::NOOP, 0).into(),
                n(O::Retn).into(),
                label("after"),
                cf(2.0).into(),
                action(support::rid::LATER, 2).into(),
                movsp(-4).into(),
                n(O::Retn).into(),
            ],
        ),
    );
}

#[test]
fn user_call_reverses_arguments_and_callee_drops_parameters() {
    expect(
        "void f(int a, string b) { SynTake(b); }
         void main() { f(1, \"x\"); }",
        with(
            main_prologue(),
            vec![
                cs("x").into(),
                ci(1).into(),
                to(O::Jsr, "f"),
                n(O::Retn).into(),
                label("f"),
                co(1).into(),
                sp(O::CpTopSp, -12, 4).into(),
                action(support::rid::TAKE, 2).into(),
                movsp(-8).into(),
                n(O::Retn).into(),
            ],
        ),
    );
}

#[test]
fn non_void_call_reserves_its_result() {
    expect(
        "int g() { return 5; } void main() { int v = g(); }",
        with(
            main_prologue(),
            vec![
                n(O::RsAddI).into(),
                n(O::RsAddI).into(),
                to(O::Jsr, "g"),
                sp(O::CpDownSp, -8, 4).into(),
                movsp(-4).into(),
                movsp(-4).into(),
                n(O::Retn).into(),
                label("g"),
                ci(5).into(),
                sp(O::CpDownSp, -8, 4).into(),
                movsp(-4).into(),
                to(O::Jmp, "gx"),
                movsp(-4).into(),
                label("gx"),
                n(O::Retn).into(),
            ],
        ),
    );
}

#[test]
fn if_always_jumps_over_its_else_part() {
    expect(
        "void main() { if (TRUE) SynNoop(); }",
        with(
            main_prologue(),
            vec![
                ci(1).into(),
                to(O::Jz, "else"),
                action(support::rid::NOOP, 0).into(),
                to(O::Jmp, "end"),
                label("else"),
                label("end"),
                n(O::Retn).into(),
            ],
        ),
    );
    expect(
        "void main() { if (FALSE) SynNoop(); else SynVec(); }",
        with(
            main_prologue(),
            vec![
                ci(0).into(),
                to(O::Jz, "else"),
                action(support::rid::NOOP, 0).into(),
                to(O::Jmp, "end"),
                label("else"),
                cf(2.0).into(),
                cf(1.0).into(),
                cf(0.0).into(),
                action(support::rid::VEC, 3).into(),
                movsp(-12).into(),
                label("end"),
                n(O::Retn).into(),
            ],
        ),
    );
}

#[test]
fn and_or_shapes() {
    expect(
        "int StartingConditional() { return 1 && 0; }",
        with(
            cond_prologue(),
            vec![
                ci(1).into(),
                sp(O::CpTopSp, -4, 4).into(),
                to(O::Jz, "and"),
                ci(0).into(),
                n(O::LogAndII).into(),
                label("and"),
                sp(O::CpDownSp, -8, 4).into(),
                movsp(-4).into(),
                to(O::Jmp, "x"),
                movsp(-4).into(),
                label("x"),
                n(O::Retn).into(),
            ],
        ),
    );
    // `||` copies its left side twice and tests both copies with JZ.
    expect(
        "int StartingConditional() { return 0 || 1; }",
        with(
            cond_prologue(),
            vec![
                ci(0).into(),
                sp(O::CpTopSp, -4, 4).into(),
                to(O::Jz, "rhs"),
                sp(O::CpTopSp, -4, 4).into(),
                to(O::Jz, "or"),
                label("rhs"),
                ci(1).into(),
                label("or"),
                n(O::LogOrII).into(),
                sp(O::CpDownSp, -8, 4).into(),
                movsp(-4).into(),
                to(O::Jmp, "x"),
                movsp(-4).into(),
                label("x"),
                n(O::Retn).into(),
            ],
        ),
    );
}

#[test]
fn while_loop_and_postfix_increment() {
    expect(
        "void main() { int i = 0; while (i < 3) i++; }",
        with(
            main_prologue(),
            vec![
                n(O::RsAddI).into(),
                ci(0).into(),
                sp(O::CpDownSp, -8, 4).into(),
                movsp(-4).into(),
                label("top"),
                sp(O::CpTopSp, -4, 4).into(),
                ci(3).into(),
                n(O::LtII).into(),
                to(O::Jz, "end"),
                sp(O::CpTopSp, -4, 4).into(),
                off(O::IncISp, -8).into(),
                movsp(-4).into(),
                to(O::Jmp, "top"),
                label("end"),
                movsp(-4).into(),
                n(O::Retn).into(),
            ],
        ),
    );
}

#[test]
fn switch_compares_each_case_then_jumps_to_default() {
    expect(
        "void main() { switch (2) { case 1: SynNoop(); break; default: break; } }",
        with(
            main_prologue(),
            vec![
                ci(2).into(),
                sp(O::CpTopSp, -4, 4).into(),
                ci(1).into(),
                n(O::EqualII).into(),
                to(O::Jnz, "c1"),
                to(O::Jmp, "d"),
                label("c1"),
                action(support::rid::NOOP, 0).into(),
                to(O::Jmp, "end"),
                label("d"),
                to(O::Jmp, "end"),
                label("end"),
                movsp(-4).into(),
                n(O::Retn).into(),
            ],
        ),
    );
}

#[test]
fn globals_routine_wraps_starting_conditional() {
    expect(
        "int gA = 4; int StartingConditional() { return gA; }",
        vec![
            n(O::RsAddI).into(),
            to(O::Jsr, "globals"),
            n(O::Retn).into(),
            label("globals"),
            n(O::RsAddI).into(),
            ci(4).into(),
            sp(O::CpDownSp, -8, 4).into(),
            movsp(-4).into(),
            n(O::SaveBp).into(),
            n(O::RsAddI).into(),
            to(O::Jsr, "main"),
            sp(O::CpDownSp, -16, 4).into(),
            movsp(-4).into(),
            n(O::RestoreBp).into(),
            movsp(-4).into(),
            n(O::Retn).into(),
            label("main"),
            sp(O::CpTopBp, -4, 4).into(),
            sp(O::CpDownSp, -8, 4).into(),
            movsp(-4).into(),
            to(O::Jmp, "x"),
            movsp(-4).into(),
            label("x"),
            n(O::Retn).into(),
        ],
    );
}

#[test]
fn deferred_block_saves_globals_and_the_frame() {
    expect(
        "int gA; int f() { SynLater(1.0, SynNoop()); return 0; } void main() { f(); }",
        vec![
            to(O::Jsr, "globals"),
            n(O::Retn).into(),
            label("globals"),
            n(O::RsAddI).into(),
            n(O::SaveBp).into(),
            to(O::Jsr, "main"),
            n(O::RestoreBp).into(),
            movsp(-4).into(),
            n(O::Retn).into(),
            label("main"),
            n(O::RsAddI).into(),
            to(O::Jsr, "f"),
            movsp(-4).into(),
            n(O::Retn).into(),
            label("f"),
            // The return slot counts in the saved stack.
            store_state(4, 4).into(),
            to(O::Jmp, "after"),
            action(support::rid::NOOP, 0).into(),
            n(O::Retn).into(),
            label("after"),
            cf(1.0).into(),
            action(support::rid::LATER, 2).into(),
            ci(0).into(),
            sp(O::CpDownSp, -8, 4).into(),
            movsp(-4).into(),
            to(O::Jmp, "x"),
            movsp(-4).into(),
            label("x"),
            n(O::Retn).into(),
        ],
    );
}

#[test]
fn functions_are_laid_out_depth_first_and_unused_ones_dropped() {
    expect(
        "void unused() { SynNoop(); }
         void c() { SynNoop(); }
         void b() { c(); }
         void a() { SynNoop(); }
         void main() { b(); a(); }",
        with(
            main_prologue(),
            vec![
                to(O::Jsr, "b"),
                to(O::Jsr, "a"),
                n(O::Retn).into(),
                label("b"),
                to(O::Jsr, "c"),
                n(O::Retn).into(),
                label("c"),
                action(support::rid::NOOP, 0).into(),
                n(O::Retn).into(),
                label("a"),
                action(support::rid::NOOP, 0).into(),
                n(O::Retn).into(),
            ],
        ),
    );
}

#[test]
fn member_reads_copy_the_whole_variable_then_destruct() {
    expect(
        "void main() { vector v; float y = v.y; }",
        with(
            main_prologue(),
            vec![
                n(O::RsAddF).into(),
                n(O::RsAddF).into(),
                n(O::RsAddF).into(),
                n(O::RsAddF).into(),
                sp(O::CpTopSp, -16, 12).into(),
                destruct(12, 4, 4).into(),
                sp(O::CpDownSp, -8, 4).into(),
                movsp(-4).into(),
                movsp(-16).into(),
                n(O::Retn).into(),
            ],
        ),
    );
}

#[test]
fn member_writes_copy_down_into_the_member() {
    expect(
        "struct P { int a; int b; }; void main() { struct P p; p.b = 2; }",
        with(
            main_prologue(),
            vec![
                n(O::RsAddI).into(),
                n(O::RsAddI).into(),
                ci(2).into(),
                sp(O::CpDownSp, -8, 4).into(),
                movsp(-4).into(),
                movsp(-8).into(),
                n(O::Retn).into(),
            ],
        ),
    );
}

#[test]
fn global_increment_and_assignment_use_the_base_pointer() {
    expect(
        "int g; void main() { g++; g = 1; }",
        vec![
            to(O::Jsr, "globals"),
            n(O::Retn).into(),
            label("globals"),
            n(O::RsAddI).into(),
            n(O::SaveBp).into(),
            to(O::Jsr, "main"),
            n(O::RestoreBp).into(),
            movsp(-4).into(),
            n(O::Retn).into(),
            label("main"),
            sp(O::CpTopBp, -4, 4).into(),
            off(O::IncIBp, -4).into(),
            movsp(-4).into(),
            ci(1).into(),
            sp(O::CpDownBp, -4, 4).into(),
            movsp(-4).into(),
            n(O::Retn).into(),
        ],
    );
}

#[test]
fn mixed_arithmetic_uses_mixed_opcodes() {
    expect(
        "void main() { float f = 2 * 1.5; }",
        with(
            main_prologue(),
            vec![
                n(O::RsAddF).into(),
                ci(2).into(),
                cf(1.5).into(),
                n(O::MulIF).into(),
                sp(O::CpDownSp, -8, 4).into(),
                movsp(-4).into(),
                movsp(-4).into(),
                n(O::Retn).into(),
            ],
        ),
    );
}

#[test]
fn struct_comparison_uses_equaltt_with_size() {
    expect(
        "struct P { int a; float b; }; int StartingConditional() { struct P p; return p == p; }",
        with(
            cond_prologue(),
            vec![
                n(O::RsAddI).into(),
                n(O::RsAddF).into(),
                sp(O::CpTopSp, -8, 8).into(),
                sp(O::CpTopSp, -16, 8).into(),
                (O::EqualTT, cotoroid_formats::ncs::Operands::Size(8)).into(),
                sp(O::CpDownSp, -16, 4).into(),
                movsp(-12).into(),
                to(O::Jmp, "x"),
                movsp(-4).into(),
                movsp(-8).into(),
                label("x"),
                n(O::Retn).into(),
            ],
        ),
    );
}

#[test]
fn script_function_defaults_are_folded() {
    // `= -1` in a prototype is one `CONSTI -1`, unlike `-1` in a body.
    expect(
        "void f(int a, int b = -1) {} void main() { f(2); }",
        with(
            main_prologue(),
            vec![
                ci(-1).into(),
                ci(2).into(),
                to(O::Jsr, "f"),
                n(O::Retn).into(),
                label("f"),
                movsp(-8).into(),
                n(O::Retn).into(),
            ],
        ),
    );
}
