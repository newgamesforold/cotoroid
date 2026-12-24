// SPDX-License-Identifier: GPL-3.0-or-later
//! Semantic errors carry the position of the offending code.

mod support;

use cotoroid_nsc::CompileError;

/// Compile `src`, expect a semantic error at `line` whose message contains `needle`.
#[track_caller]
fn semantic(src: &str, line: u32, needle: &str) {
    match support::compile(src) {
        Err(CompileError::Semantic { pos, msg }) => {
            assert_eq!(pos.line, line, "line of `{msg}`");
            assert_eq!(pos.file, "test");
            assert!(msg.contains(needle), "`{msg}` lacks `{needle}`");
        }
        other => panic!("expected a semantic error, got {other:?}"),
    }
}

#[test]
fn undefined_identifier() {
    semantic(
        "void main() {\n  int a = b;\n}",
        2,
        "undefined identifier `b`",
    );
    semantic(
        "void main() {\n\n  nope();\n}",
        3,
        "undefined function `nope`",
    );
}

#[test]
fn type_mismatch() {
    semantic("void main() {\n  int a = \"x\";\n}", 2, "type mismatch");
    semantic(
        "void main() {\n  float f = 1.0;\n  f = f + \"s\";\n}",
        3,
        "type mismatch",
    );
    semantic("void main() {\n  if (1.0) {}\n}", 2, "condition");
    semantic("void main() {\n  SynTake(3);\n}", 2, "type mismatch");
}

#[test]
fn wrong_argument_count() {
    semantic("void main() {\n  SynAdd(1);\n}", 2, "at least 2 arguments");
    semantic("void main() {\n  SynNoop(1);\n}", 2, "takes 0 arguments");
    semantic(
        "void f(int a) {}\nvoid main() {\n  f(1, 2);\n}",
        3,
        "takes 1 arguments",
    );
    semantic(
        "void f(int a, int b = 2) {}\nvoid main() {\n  f();\n}",
        3,
        "at least 1 arguments",
    );
}

#[test]
fn non_constant_case_label() {
    semantic(
        "void main() {\n  int k = 1;\n  switch (k) {\n    case k: break;\n  }\n}",
        4,
        "constant",
    );
}

#[test]
fn missing_return() {
    semantic(
        "int f() {\n  if (TRUE) return 1;\n}\nvoid main() { f(); }",
        1,
        "return",
    );
    semantic(
        "int StartingConditional() {\n  int a = 1;\n}",
        1,
        "not all control paths",
    );
}

#[test]
fn duplicate_definitions() {
    semantic(
        "void f() {}\nvoid f() {}\nvoid main() {}",
        2,
        "already defined",
    );
    semantic("int g;\nint g;\nvoid main() {}", 2, "already defined");
    semantic("void main() {\n  int a;\n  int a;\n}", 3, "already defined");
    semantic(
        "struct S { int a; };\nstruct S { int b; };\nvoid main() {}",
        2,
        "already defined",
    );
    semantic("void SynNoop() {}\nvoid main() {}", 1, "engine routine");
}

#[test]
fn break_and_continue_outside_loops() {
    semantic("void main() {\n  break;\n}", 2, "`break`");
    semantic(
        "void main() {\n  switch (1) { default:\n    continue;\n  }\n}",
        3,
        "`continue`",
    );
}

#[test]
fn void_used_as_value() {
    semantic("void main() {\n  int a = SynNoop();\n}", 2, "`void`");
    semantic(
        "void f() {}\nvoid main() {\n  int a = 1 + f();\n}",
        3,
        "`void`",
    );
}

#[test]
fn return_mismatches() {
    semantic("void main() {\n  return 1;\n}", 2, "cannot return a value");
    semantic(
        "int StartingConditional() {\n  return;\n}",
        2,
        "needs a value",
    );
}

#[test]
fn no_entry_point() {
    assert_eq!(
        support::compile("int helper() { return 1; }"),
        Err(CompileError::NoEntryPoint)
    );
    assert_eq!(support::compile(""), Err(CompileError::NoEntryPoint));
}

#[test]
fn errors_inside_includes_name_the_include() {
    let r = support::compile_with(
        "#include \"lib\"\nvoid main() { }",
        &[("lib", "void x() {\n  int a = zz;\n}")],
    );
    match r {
        Err(CompileError::Semantic { pos, .. }) => {
            assert_eq!((pos.file.as_str(), pos.line), ("lib", 2));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn called_prototype_without_body() {
    semantic("void f();\nvoid main() { f(); }", 1, "never defined");
}

#[test]
fn bad_members_and_assignments() {
    semantic(
        "void main() {\n  vector v;\n  float q = v.q;\n}",
        3,
        "no member",
    );
    semantic(
        "void main() {\n  int i;\n  float q = i.x;\n}",
        3,
        "no members",
    );
    semantic("void main() {\n  TRUE = 2;\n}", 2, "constant");
    semantic("void main() {\n  float f;\n  f++;\n}", 3, "`int` variable");
}

#[test]
fn non_constant_default_value() {
    semantic(
        "int g() { return 1; }\nvoid f(int a = g()) {}\nvoid main() {\n  f();\n}",
        2,
        "default value must be a constant",
    );
}

#[test]
fn declaration_skipped_by_a_case_label() {
    semantic(
        "void main() {\n  switch (1) {\n    case 1:\n      int t = 2;\n    default: break;\n  }\n}",
        4,
        "skipped by a later label",
    );
}
