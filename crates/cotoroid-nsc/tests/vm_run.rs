// SPDX-License-Identifier: GPL-3.0-or-later
//! Compiled synthetic scripts run on the NCS VM and compute what the source says.

mod support;

use cotoroid_ncs::vm::{Outcome, Value};
use support::{cond, rid, run};

#[test]
fn arithmetic_and_precedence() {
    assert_eq!(
        cond("int StartingConditional() { return 2 + 3 * 4 - 10 / 3 % 2; }"),
        2 + 3 * 4 - 10 / 3 % 2
    );
    assert_eq!(cond("int StartingConditional() { return -7 / 2; }"), -3);
    assert_eq!(cond("int StartingConditional() { return -(3 - 10); }"), 7);
}

#[test]
fn bit_operations_and_shifts() {
    assert_eq!(
        cond("int StartingConditional() { return (0x0F & 0x3C) | (1 ^ 3) | (1 << 8); }"),
        (0x0F & 0x3C) | (1 ^ 3) | (1 << 8)
    );
    assert_eq!(cond("int StartingConditional() { return ~5; }"), !5);
    assert_eq!(cond("int StartingConditional() { return -16 >> 2; }"), -4);
    assert_eq!(
        cond("int StartingConditional() { return -16 >>> 28; }"),
        cotoroid_ncs::vm::unsigned_shift_right(-16, 28)
    );
}

#[test]
fn comparisons_and_logic() {
    let src = "int StartingConditional() {
        int n = 0;
        if (1 < 2) n = n + 1;
        if (2 <= 2) n = n + 2;
        if (3 > 4) n = n + 4;
        if (4 >= 4) n = n + 8;
        if (5 == 5 && 6 != 7) n = n + 16;
        if (0 || 1) n = n + 32;
        if (!0) n = n + 64;
        if (1 && 0) n = n + 128;
        return n;
    }";
    assert_eq!(cond(src), 1 + 2 + 8 + 16 + 32 + 64);
}

#[test]
fn and_skips_its_right_side() {
    // `&&` does not evaluate the right side when the left is false: the division by zero
    // would abort the run.
    let src = "int StartingConditional() { int z = 0; return 0 && (1 / z); }";
    assert_eq!(cond(src), 0);
}

#[test]
fn mixed_int_float_arithmetic() {
    let src = "int StartingConditional() {
        float f = 1 + 0.5;
        f = f * 2;
        f = 3 - f;
        float g = 9.0 / 2;
        if (f == 0.0 && g == 4.5 && 2.0 > 1.5) return 1;
        return 0;
    }";
    assert_eq!(cond(src), 1);
}

#[test]
fn strings_concatenate_and_compare() {
    let src = r#"int StartingConditional() {
        string s = "ab";
        s = s + "cd";
        s += SYN_WORD;
        if (s == "abcdsyn" && s != "x") return 1;
        return 0;
    }"#;
    assert_eq!(cond(src), 1);
}

#[test]
fn loops_while_do_for_with_break_and_continue() {
    let src = "int StartingConditional() {
        int total = 0;
        int i = 0;
        while (i < 10) { i++; if (i == 3) continue; if (i == 8) break; total += i; }
        int j = 0;
        do { j += 2; } while (j < 7);
        int k;
        for (k = 0; k < 4; k++) { int sq = k * k; total = total + sq; }
        for (k = 0; ; ++k) { if (k > 2) break; }
        return total * 100 + j * 10 + k;
    }";
    let mut total = 0;
    let mut i = 0;
    while i < 10 {
        i += 1;
        if i == 3 {
            continue;
        }
        if i == 8 {
            break;
        }
        total += i;
    }
    total += 1 + 4 + 9;
    assert_eq!(cond(src), total * 100 + 8 * 10 + 3);
}

#[test]
fn switch_falls_through_and_defaults() {
    let src = "int pick(int n) {
        int r = 0;
        switch (n) {
            case 1: r += 1;
            case 2: { int t = 2; r += t; break; }
            case SYN_SEVEN: r = 70; break;
            case -1: return 99;
            default: r = 5;
        }
        return r;
    }
    int StartingConditional() {
        return pick(1) * 1000000 + pick(2) * 10000 + pick(7) * 100 + pick(3) + pick(-1) * 0;
    }";
    assert_eq!(cond(src), 3 * 1_000_000 + 2 * 10000 + 70 * 100 + 5);
    let src = "int StartingConditional() { switch (4) { case 1: return 1; default: return 2; } }";
    assert_eq!(cond(src), 2);
    let src = "int StartingConditional() { int r = 9; switch (4) { case 1: r = 1; } return r; }";
    assert_eq!(cond(src), 9);
}

#[test]
fn recursion_and_parameters() {
    let src = "int fib(int n) { if (n < 2) return n; return fib(n - 1) + fib(n - 2); }
    int sub3(int a, int b, int c = 100) { return a - b * 10 + c; }
    int StartingConditional() { return fib(12) * 1000 + sub3(7, 2) + sub3(1, 0, 0); }";
    assert_eq!(cond(src), 144 * 1000 + (7 - 20 + 100) + 1);
}

#[test]
fn prototypes_allow_later_definitions() {
    let src = "int twice(int n);
    int StartingConditional() { return twice(21); }
    int twice(int n) { return n * 2; }";
    assert_eq!(cond(src), 42);
}

#[test]
fn globals_are_shared_by_functions() {
    let src = "int gCount = 5;
    int gOther;
    void bump() { gCount++; gCount += 10; gOther = gCount; }
    int StartingConditional() { bump(); bump(); --gCount; return gCount * 100 + gOther; }";
    assert_eq!(cond(src), 26 * 100 + 27);
    let src = "int gA = 3; void main() { gA = gA * 2; }";
    let (report, _) = run(src);
    assert!(matches!(report.outcome, Outcome::Completed { .. }));
    assert!(
        report.stack.is_empty(),
        "main leaves nothing: {:?}",
        report.stack
    );
}

#[test]
fn structs_copy_compare_and_return() {
    let src = "struct Pair { int a; float b; string c; };
    struct Pair make(int n) { struct Pair p; p.a = n; p.b = 0.5; p.c = \"z\"; return p; }
    int StartingConditional() {
        struct Pair x = make(4);
        struct Pair y = x;
        y.a += 1;
        int same = (x == y);
        y.a = 4;
        int now = (x == y);
        if (make(9).a == 9 && x.c == \"z\" && x.b == 0.5 && !same && now && x != make(1)) return 1;
        return 0;
    }";
    assert_eq!(cond(src), 1);
}

#[test]
fn nested_structs() {
    let src = "struct In { int v; int w; };
    struct Out { int pre; struct In in; };
    int StartingConditional() {
        struct Out o;
        o.pre = 1; o.in.v = 2; o.in.w = 3;
        o.in.w++;
        struct In i = o.in;
        return o.pre * 100 + i.v * 10 + o.in.w;
    }";
    assert_eq!(cond(src), 124);
}

#[test]
fn vectors() {
    let src = "int StartingConditional() {
        vector v = [1.0, 2.0, 3.0];
        vector w = v + [1.0, 1.0, 1.0];
        w = w * 2.0;
        w = w - v;
        float s = w.x + w.y + w.z;
        vector u = 2.0 * v / 2.0;
        if (s == 12.0 && u == v && w != v && SynVec().y == 0.0) return 1;
        return 0;
    }";
    // SynVec is stubbed: it returns the zero vector.
    assert_eq!(cond(src), 1);
}

#[test]
fn ternary_and_compound_assignment() {
    let src = "int StartingConditional() {
        int a = 6;
        a *= 7; a -= 2; a /= 4; a %= 7; a <<= 3; a >>= 1; a |= 1; a &= 13; a ^= 2;
        int b = a > 3 ? 100 : 200;
        return a * 1000 + b;
    }";
    let mut a: i32 = 6;
    a *= 7;
    a -= 2;
    a /= 4;
    a %= 7;
    a <<= 3;
    a >>= 1;
    a |= 1;
    a &= 13;
    a ^= 2;
    let b = if a > 3 { 100 } else { 200 };
    assert_eq!(cond(src), a * 1000 + b);
}

#[test]
fn increments_return_old_and_new_values() {
    let src = "int StartingConditional() { int i = 5; int a = i++; int b = ++i; int c = i--; int d = --i; return a * 1000 + b * 100 + c * 10 + d; }";
    assert_eq!(cond(src), 5 * 1000 + 7 * 100 + 7 * 10 + 5);
}

#[test]
fn engine_calls_fill_defaults() {
    let src = "void main() { int n = SynPick(1); SynTake(\"x\"); object o = SynSelf(); }";
    let bytes = support::compile(src).unwrap();
    let reg = support::registry();
    let prog = cotoroid_ncs::vm::Program::from_bytes("t", &bytes).unwrap();
    let vm = cotoroid_ncs::vm::Vm::new(&reg);
    let mut host = cotoroid_ncs::vm::StubHost::new();
    let report = vm.run(
        &prog,
        &cotoroid_ncs::vm::ScriptContext::new(support::CALLER),
        &mut host,
    );
    assert!(
        matches!(report.outcome, Outcome::Completed { .. }),
        "{:?}",
        report.outcome
    );
    let calls = host.calls();
    assert_eq!(calls.len(), 3);
    assert_eq!((calls[0].routine, calls[0].supplied), (rid::PICK, 3));
    assert_eq!((calls[1].routine, calls[1].supplied), (rid::TAKE, 2));
    assert_eq!((calls[2].routine, calls[2].supplied), (rid::SELF, 1));
}

#[test]
fn deferred_actions_capture_the_locals() {
    // The deferred assignment runs on a copy of the frame: its result is the copy's top cell.
    let src = "void main() { int x = 20; int r = 1; SynLater(1.0, r = x * 2 + r); r = 7; }";
    let (report, followed) = run(src);
    assert!(
        matches!(report.outcome, Outcome::Completed { .. }),
        "{:?}",
        report.outcome
    );
    assert_eq!(followed.len(), 1);
    assert_eq!(
        followed[0].outcome,
        Outcome::Completed {
            return_value: Some(Value::Int(41))
        }
    );
}

#[test]
fn deferred_actions_see_globals_and_nest() {
    let src = "int g = 3;
    void main() { int x = 10; SynAssign(OBJECT_SELF, SynLater(0.5, x = x + g)); }";
    let (report, followed) = run(src);
    assert!(
        matches!(report.outcome, Outcome::Completed { .. }),
        "{:?}",
        report.outcome
    );
    assert_eq!(followed.len(), 2);
    assert!(followed.iter().any(|f| f.outcome
        == Outcome::Completed {
            return_value: Some(Value::Int(13))
        }));
}

#[test]
fn deferred_user_function_call() {
    let src = "void helper(int n) { SynTake(SynName(n)); }
    void main() { int k = 4; SynLater(2.0, helper(k)); }";
    let (report, followed) = run(src);
    assert!(
        matches!(report.outcome, Outcome::Completed { .. }),
        "{:?}",
        report.outcome
    );
    assert_eq!(followed.len(), 1);
    assert!(matches!(followed[0].outcome, Outcome::Completed { .. }));
}

#[test]
fn engine_types_and_object_constants() {
    let src = "int StartingConditional() {
        effect e = SynEffect(2);
        location l = SynPlace([1.0, 2.0, 3.0], 90.0);
        object o = OBJECT_SELF;
        if (o == OBJECT_INVALID) return 0;
        if (SynSelf(OBJECT_INVALID) != OBJECT_INVALID) return 0;
        return TRUE;
    }";
    assert_eq!(cond(src), 1);
}

#[test]
fn early_returns_unwind_nested_scopes() {
    let src = "int f(int n) {
        int a = 1;
        while (TRUE) {
            int b = 2;
            if (n > 0) { int c = 3; return a + b + c + n; }
            return -1;
        }
        return 0;
    }
    int StartingConditional() { int z = 100; return f(4) + f(0) + z; }";
    assert_eq!(cond(src), 10 - 1 + 100);
}

#[test]
fn includes_are_compiled_in() {
    let src = "#include \"lib\"\nint StartingConditional() { return libValue(LIB_BASE); }";
    let bytes = support::compile_with(
        src,
        &[(
            "lib",
            "int LIB_BASE = 40; int libValue(int n) { return n + 2; }",
        )],
    )
    .unwrap();
    let reg = support::registry();
    let prog = cotoroid_ncs::vm::Program::from_bytes("t", &bytes).unwrap();
    let vm = cotoroid_ncs::vm::Vm::new(&reg);
    let mut host = cotoroid_ncs::vm::StubHost::new();
    let report = vm.run(
        &prog,
        &cotoroid_ncs::vm::ScriptContext::new(support::CALLER),
        &mut host,
    );
    assert_eq!(
        report.outcome,
        Outcome::Completed {
            return_value: Some(Value::Int(42))
        }
    );
}

#[test]
fn continue_out_of_a_switch_pops_the_switch_value() {
    let src = "int StartingConditional() {
        int i = 0; int n = 0;
        while (i < 6) {
            i++;
            switch (i % 3) { case 0: continue; case 1: { int t = 10; n += t; } break; default: n += 1; }
            n += 100;
        }
        return n;
    }";
    // i = 1..6: i%3 = 1,2,0,1,2,0 -> 110 + 101 + 0 + 110 + 101 + 0.
    assert_eq!(cond(src), 422);
}

#[test]
fn break_inside_a_switch_leaves_only_the_switch() {
    let src = "int StartingConditional() {
        int i = 0; int stop = 0;
        for (i = 0; i < 100; i++) {
            switch (i) { case 4: { int z = 1; stop = z; break; } default: break; }
            if (stop) break;
        }
        return i;
    }";
    assert_eq!(cond(src), 4);
}

#[test]
fn locals_declared_in_cases() {
    // In a block inside a case, and directly in the last section (no label can skip it).
    let src = "int pick(int k) {
        int r = 0;
        switch (k) {
            case 1: { int a = 5; r = a; } break;
            case 2: r = 7;
            default: int b = r + 1; r = b * 2;
        }
        return r;
    }
    int StartingConditional() { return pick(1) * 10000 + pick(2) * 100 + pick(3); }";
    assert_eq!(cond(src), 5 * 10000 + 16 * 100 + 2);
}

#[test]
fn the_shrunk_fuzz_program_no_longer_faults() {
    // A declaration in a case that a later label skips: refused, as the original compiler does.
    let src = "struct S { int n; float m; }; int g = 4; int f(int p) { return p + g; }
    void main() { int a = 1; int b = 2; vector v; struct S s;
    while ((-(a += f(a)))) { switch (a++) { case 1: continue; case -2: int t = --b; default: break; } }
    return;}";
    assert!(support::compile(src).is_err());
    // The same program with the declaration in a block runs cleanly.
    let ok = src.replace("int t = --b;", "{ int t = --b; }");
    let (report, _) = run(&ok);
    assert!(
        matches!(
            report.outcome,
            Outcome::Completed { .. } | Outcome::BudgetExhausted
        ),
        "{:?}",
        report.outcome
    );
}
