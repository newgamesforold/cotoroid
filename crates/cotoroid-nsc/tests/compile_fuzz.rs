// SPDX-License-Identifier: GPL-3.0-or-later
//! The whole compiler never panics: random token soups and random well-formed-ish programs.
//! Every program that compiles must also decode as NCS.

mod support;

use cotoroid_formats::ncs::Ncs;
use proptest::prelude::*;

const TOKENS: &[&str] = &[
    "int",
    "float",
    "string",
    "object",
    "void",
    "vector",
    "struct",
    "effect",
    "location",
    "action",
    "if",
    "else",
    "while",
    "do",
    "for",
    "switch",
    "case",
    "default",
    "break",
    "continue",
    "return",
    "main",
    "StartingConditional",
    "SynAdd",
    "SynLater",
    "SynVec",
    "SynNoop",
    "SynPick",
    "a",
    "b",
    "S",
    "x",
    "TRUE",
    "OBJECT_SELF",
    "(",
    ")",
    "{",
    "}",
    "[",
    "]",
    ";",
    ",",
    ":",
    ".",
    "?",
    "=",
    "+=",
    "-=",
    "++",
    "--",
    "+",
    "-",
    "*",
    "/",
    "%",
    "<<",
    ">>",
    ">>>",
    "&",
    "|",
    "^",
    "~",
    "!",
    "&&",
    "||",
    "==",
    "!=",
    "<",
    ">",
    "<=",
    ">=",
    "0",
    "1",
    "-1",
    "2.5",
    "\"s\"",
    "#include \"lib\"\n",
];

fn compile_never_panics(src: &str) {
    let r = support::compile_with(
        src,
        &[("lib", "int libv = 1; int libf(int a) { return a; }")],
    );
    if let Ok(bytes) = r {
        Ncs::parse(&bytes).expect("compiled output decodes");
    }
}

/// A random expression of roughly the given depth.
fn expr(depth: u32) -> BoxedStrategy<String> {
    let leaf = prop_oneof![
        Just("a".to_string()),
        Just("b".to_string()),
        Just("g".to_string()),
        Just("1".to_string()),
        Just("0".to_string()),
        Just("2.5".to_string()),
        Just("\"q\"".to_string()),
        Just("TRUE".to_string()),
        Just("SYN_SEVEN".to_string()),
        Just("v.x".to_string()),
        Just("s.n".to_string()),
        Just("SynAdd(a, b)".to_string()),
        Just("f(a)".to_string()),
    ];
    if depth == 0 {
        return leaf.boxed();
    }
    let sub = expr(depth - 1);
    prop_oneof![
        leaf,
        (
            sub.clone(),
            prop::sample::select(vec![
                "+", "-", "*", "/", "%", "&&", "||", "==", "!=", "<", ">=", "&", "|", "^", "<<",
                ">>", ">>>",
            ]),
            sub.clone()
        )
            .prop_map(|(l, o, r)| format!("({l} {o} {r})")),
        sub.clone().prop_map(|e| format!("(-{e})")),
        sub.clone().prop_map(|e| format!("(!{e})")),
        (sub.clone(), sub.clone(), sub.clone()).prop_map(|(c, t, e)| format!("({c} ? {t} : {e})")),
        sub.clone().prop_map(|e| format!("(a = {e})")),
        sub.prop_map(|e| format!("(a += {e})")),
        Just("a++".to_string()),
        Just("--b".to_string()),
    ]
    .boxed()
}

fn stmt(depth: u32) -> BoxedStrategy<String> {
    let e = expr(2);
    let simple = prop_oneof![
        e.clone().prop_map(|e| format!("{e};")),
        e.clone().prop_map(|e| format!("int t = {e};")),
        e.clone().prop_map(|e| format!("return {e};")),
        Just("return;".to_string()),
        Just("break;".to_string()),
        Just("continue;".to_string()),
        e.clone().prop_map(|e| format!("SynLater(1.0, a = {e});")),
    ];
    if depth == 0 {
        return simple.boxed();
    }
    let sub = stmt(depth - 1);
    prop_oneof![
        simple,
        (e.clone(), sub.clone(), sub.clone())
            .prop_map(|(c, t, f)| format!("if ({c}) {{ {t} }} else {{ {f} }}")),
        (e.clone(), sub.clone()).prop_map(|(c, b)| format!("while ({c}) {{ {b} }}")),
        (e.clone(), sub.clone()).prop_map(|(c, b)| format!("do {{ {b} }} while ({c});")),
        (e.clone(), sub.clone()).prop_map(|(c, b)| format!("for (a = 0; {c}; a++) {{ {b} }}")),
        (e, sub.clone(), sub).prop_map(|(c, x, y)| format!(
            "switch ({c}) {{ case 1: {x} case -2: {y} default: break; }}"
        )),
    ]
    .boxed()
}

fn program() -> impl Strategy<Value = String> {
    (
        prop::collection::vec(stmt(2), 0..6),
        prop::bool::ANY,
        prop::bool::ANY,
    )
        .prop_map(|(body, sc, globals)| {
            let mut s = String::from("struct S { int n; float m; };\n");
            if globals {
                s.push_str("int g = 4;\n");
            } else {
                s.push_str("const int g = 4;\n");
            }
            s.push_str("int f(int p) { return p + g; }\n");
            s.push_str(if sc {
                "int StartingConditional()"
            } else {
                "void main()"
            });
            s.push_str(" { int a = 1; int b = 2; vector v; struct S s;\n");
            for st in body {
                s.push_str(&st);
                s.push('\n');
            }
            s.push_str("return");
            s.push_str(if sc { " 0;" } else { ";" });
            s.push_str("}\n");
            s
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn token_soup_never_panics(toks in prop::collection::vec(prop::sample::select(TOKENS), 0..80)) {
        compile_never_panics(&toks.join(" "));
    }

    #[test]
    fn soup_inside_main_never_panics(toks in prop::collection::vec(prop::sample::select(TOKENS), 0..40)) {
        compile_never_panics(&format!("int g; struct S {{ int n; }};\nvoid main() {{ int a; int b; {} }}", toks.join(" ")));
    }

    #[test]
    fn random_programs_never_panic(src in program()) {
        compile_never_panics(&src);
    }

    #[test]
    fn random_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..200)) {
        let _ = cotoroid_nsc::compile(&bytes, &cotoroid_nsc::NoIncludes, &support::engine(), &cotoroid_nsc::Options::default());
    }
}

#[test]
fn random_programs_mostly_compile() {
    // Guard against a generator that only produces rejected programs.
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;
    let mut runner = TestRunner::deterministic();
    let mut ok = 0;
    for _ in 0..64 {
        let src = program().new_tree(&mut runner).unwrap().current();
        if support::compile(&src).is_ok() {
            ok += 1;
        }
    }
    assert!(ok >= 8, "only {ok} of 64 generated programs compiled");
}

/// Run a compiled program; a stack, type or jump fault means the code generator lost track
/// of the stack.
fn run_checks_stack(src: &str) {
    use cotoroid_ncs::vm::{Limits, Outcome, Program, ScriptContext, StubHost, Vm};
    let Ok(bytes) = support::compile(src) else {
        return;
    };
    let reg = support::registry();
    let prog = Program::from_bytes("fuzz", &bytes).expect("program loads");
    let limits = Limits {
        instruction_budget: 20_000,
        ..Limits::default()
    };
    let vm = Vm::new(&reg).with_limits(limits);
    let mut host = StubHost::following(vm, &prog, 2, 8);
    let report = vm.run(&prog, &ScriptContext::new(support::CALLER), &mut host);
    match &report.outcome {
        Outcome::Completed { .. } => {
            let want = usize::from(src.contains("StartingConditional"));
            assert_eq!(report.stack.len(), want, "stack left behind by\n{src}");
        }
        Outcome::BudgetExhausted => {}
        Outcome::Aborted { error } => assert!(
            matches!(
                error.kind(),
                "division_by_zero" | "integer_overflow" | "string_budget"
            ),
            "{} in\n{src}",
            error.kind()
        ),
    }
    for f in host.followed() {
        if let Outcome::Aborted { error } = &f.outcome {
            assert!(
                matches!(
                    error.kind(),
                    "division_by_zero" | "integer_overflow" | "string_budget"
                ),
                "deferred {} in\n{src}",
                error.kind()
            );
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn random_programs_keep_the_stack_balanced(src in program()) {
        run_checks_stack(&src);
    }
}
