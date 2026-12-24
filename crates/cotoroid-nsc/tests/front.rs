// SPDX-License-Identifier: GPL-3.0-or-later
//! Front-end tests: preprocessor, lexer, parser. All sources are synthetic.

use cotoroid_nsc::ast::*;
use cotoroid_nsc::lex::{self, Keyword, Punct, TokKind};
use cotoroid_nsc::{CompileError, NoIncludes, Pos, parse, pre};
use std::collections::BTreeMap;

type Files = BTreeMap<String, Vec<u8>>;

fn files(list: &[(&str, &str)]) -> Files {
    list.iter()
        .map(|(n, s)| ((*n).to_string(), s.as_bytes().to_vec()))
        .collect()
}

fn toks(src: &str) -> Vec<TokKind> {
    let unit = pre::preprocess(src.as_bytes(), "t", &NoIncludes).expect("pre");
    lex::lex(&unit)
        .expect("lex")
        .into_iter()
        .map(|t| t.kind)
        .collect()
}

fn lex_err(src: &str) -> CompileError {
    let unit = pre::preprocess(src.as_bytes(), "t", &NoIncludes).expect("pre");
    lex::lex(&unit).expect_err("lex should fail")
}

fn program_with(src: &str, f: &Files) -> Result<Program, CompileError> {
    let unit = pre::preprocess(src.as_bytes(), "main", f)?;
    let t = lex::lex(&unit)?;
    parse::parse(&t)
}

fn prog(src: &str) -> Program {
    program_with(src, &Files::new()).unwrap_or_else(|e| panic!("{e}"))
}

fn parse_err(src: &str) -> CompileError {
    program_with(src, &Files::new()).expect_err("should fail")
}

/// The first function body's statements.
fn body(src: &str) -> Vec<Stmt> {
    let p = prog(&format!("void main() {{ {src} }}"));
    match p.items.into_iter().next() {
        Some(Item::Function(Function { body: Some(b), .. })) => b.stmts,
        other => panic!("not a function: {other:?}"),
    }
}

/// S-expression rendering of an expression, for shape assertions.
fn sx(e: &Expr) -> String {
    match &e.kind {
        ExprKind::Int(v) => v.to_string(),
        ExprKind::Float(v) => format!("{v:?}f"),
        ExprKind::Str(s) => format!("{s:?}"),
        ExprKind::Vector(c) => format!("[{} {} {}]", sx(&c[0]), sx(&c[1]), sx(&c[2])),
        ExprKind::Ident(n) => n.clone(),
        ExprKind::Call { name, args } => {
            let a: Vec<_> = args.iter().map(sx).collect();
            format!("{name}({})", a.join(" "))
        }
        ExprKind::Field { base, field } => format!("{}.{field}", sx(base)),
        ExprKind::Unary { op, operand } => format!("({op:?} {})", sx(operand)),
        ExprKind::Binary { op, lhs, rhs } => format!("({op:?} {} {})", sx(lhs), sx(rhs)),
        ExprKind::Assign { op, target, value } => {
            format!("({op:?}= {} {})", sx(target), sx(value))
        }
        ExprKind::IncDec { op, prefix, target } => {
            format!(
                "({op:?}{} {})",
                if *prefix { "pre" } else { "post" },
                sx(target)
            )
        }
        ExprKind::Ternary {
            cond,
            then_expr,
            else_expr,
        } => format!("(? {} {} {})", sx(cond), sx(then_expr), sx(else_expr)),
    }
}

fn expr(src: &str) -> String {
    let s = body(&format!("{src};"));
    match &s[0].kind {
        StmtKind::Expr(e) => sx(e),
        other => panic!("not an expression statement: {other:?}"),
    }
}

// ---------------------------------------------------------------- lexer

#[test]
fn lex_keywords_and_types() {
    let t = toks(
        "int float string object void vector effect event location talent itemproperty action struct if else while do for switch case default break continue return const",
    );
    assert_eq!(t.len(), 25 + 1);
    assert!(matches!(t[0], TokKind::Type(Type::Int)));
    assert!(matches!(t[10], TokKind::Type(Type::ItemProperty)));
    assert!(matches!(t[12], TokKind::Kw(Keyword::Struct)));
    assert!(matches!(t[24], TokKind::Kw(Keyword::Const)));
    assert!(matches!(t[25], TokKind::Eof));
}

#[test]
fn lex_identifiers_are_not_keywords() {
    let t = toks("OBJECT_SELF TRUE integer _x a1 If");
    for k in &t[..6] {
        assert!(matches!(k, TokKind::Ident(_)), "{k:?}");
    }
}

#[test]
fn lex_numbers() {
    let t = toks("0 42 0x1F 0xFFFFFFFF 4294967295 1.0 1.0f 1f 1. .5 2.5e2 1e-2");
    assert_eq!(t[0], TokKind::Int(0));
    assert_eq!(t[1], TokKind::Int(42));
    assert_eq!(t[2], TokKind::Int(31));
    assert_eq!(t[3], TokKind::Int(-1));
    assert_eq!(t[4], TokKind::Int(-1));
    assert_eq!(t[5], TokKind::Float(1.0));
    assert_eq!(t[6], TokKind::Float(1.0));
    assert_eq!(t[7], TokKind::Float(1.0));
    assert_eq!(t[8], TokKind::Float(1.0));
    assert_eq!(t[9], TokKind::Float(0.5));
    assert_eq!(t[10], TokKind::Float(250.0));
    assert_eq!(t[11], TokKind::Float(0.01));
}

#[test]
fn lex_bad_numbers() {
    for s in ["0x", "0xG", "12abc", "4294967296", "0x123456789", "1.5x"] {
        assert!(matches!(lex_err(s), CompileError::Lex { .. }), "{s}");
    }
}

#[test]
fn lex_strings_and_escapes() {
    let t = toks(r#""a\nb" "q\"q" "back\\" "tab\t" "\x" "caf\xe9""#);
    assert_eq!(t[0], TokKind::Str("a\nb".into()));
    assert_eq!(t[1], TokKind::Str("q\"q".into()));
    assert_eq!(t[2], TokKind::Str("back\\".into()));
    assert_eq!(t[3], TokKind::Str("tab\t".into()));
    assert_eq!(t[4], TokKind::Str("\\x".into()));
    assert_eq!(t[5], TokKind::Str("caf\\xe9".into()));
}

#[test]
fn lex_latin1_string_bytes_survive() {
    let unit = pre::preprocess(b"\"caf\xe9\"", "t", &NoIncludes).unwrap();
    let t = lex::lex(&unit).unwrap();
    assert_eq!(t[0].kind, TokKind::Str("caf\u{e9}".into()));
}

#[test]
fn lex_unterminated_string_and_comment() {
    assert!(matches!(lex_err("\"abc"), CompileError::Lex { .. }));
    assert!(matches!(lex_err("/* abc"), CompileError::Lex { .. }));
}

#[test]
fn lex_comments_and_lines() {
    let unit = pre::preprocess(b"a // x\n/* b\nc */ d\n\ne", "t", &NoIncludes).unwrap();
    let t = lex::lex(&unit).unwrap();
    let lines: Vec<u32> = t.iter().map(|t| t.pos.line).collect();
    assert_eq!(lines[..3], [1, 3, 5]);
    assert_eq!(t[0].pos.file, "t");
}

#[test]
fn lex_all_operators() {
    use Punct as P;
    let t = toks(
        "{ } ( ) [ ] ; , : ? . = + - * / % == != < > <= >= && || ! & | ^ ~ << >> >>> ++ -- += -= *= /= %= &= |= ^= <<= >>= >>>=",
    );
    let want = [
        P::LBrace,
        P::RBrace,
        P::LParen,
        P::RParen,
        P::LBracket,
        P::RBracket,
        P::Semi,
        P::Comma,
        P::Colon,
        P::Question,
        P::Dot,
        P::Assign,
        P::Plus,
        P::Minus,
        P::Star,
        P::Slash,
        P::Percent,
        P::EqEq,
        P::NotEq,
        P::Lt,
        P::Gt,
        P::Le,
        P::Ge,
        P::AndAnd,
        P::OrOr,
        P::Bang,
        P::Amp,
        P::Pipe,
        P::Caret,
        P::Tilde,
        P::Shl,
        P::Shr,
        P::UShr,
        P::PlusPlus,
        P::MinusMinus,
        P::PlusAssign,
        P::MinusAssign,
        P::StarAssign,
        P::SlashAssign,
        P::PercentAssign,
        P::AmpAssign,
        P::PipeAssign,
        P::CaretAssign,
        P::ShlAssign,
        P::ShrAssign,
        P::UShrAssign,
    ];
    assert_eq!(t.len(), want.len() + 1);
    for (k, p) in t.iter().zip(want) {
        assert_eq!(*k, TokKind::Punct(p));
    }
}

#[test]
fn lex_maximal_munch() {
    use Punct as P;
    let t = toks("a>>>=b a>>>b a>>=b a>>b a+++b");
    let puncts: Vec<_> = t
        .iter()
        .filter_map(|k| match k {
            TokKind::Punct(p) => Some(*p),
            _ => None,
        })
        .collect();
    assert_eq!(
        puncts,
        [
            P::UShrAssign,
            P::UShr,
            P::ShrAssign,
            P::Shr,
            P::PlusPlus,
            P::Plus
        ]
    );
}

#[test]
fn lex_bad_character() {
    assert!(matches!(lex_err("a @ b"), CompileError::Lex { .. }));
    assert!(matches!(lex_err("a \u{e9}"), CompileError::Lex { .. }));
}

#[test]
fn lex_define_substitutes_and_undef() {
    let t = toks("#define FOO 42\nFOO + FOOD\n#undef FOO\nFOO");
    assert_eq!(t[0], TokKind::Int(42));
    assert_eq!(t[1], TokKind::Punct(Punct::Plus));
    assert_eq!(t[2], TokKind::Ident("FOOD".into()));
    assert_eq!(t[3], TokKind::Ident("FOO".into()));
}

#[test]
fn lex_define_value_is_not_recursively_expanded() {
    let t = toks("#define A A + 1\nA");
    assert_eq!(t[0], TokKind::Ident("A".into()));
    assert_eq!(t[2], TokKind::Int(1));
    assert_eq!(t.len(), 4);
}

#[test]
fn lex_unknown_directive_is_an_error() {
    let e = lex_err("int a;\n#pragma foo\n");
    match e {
        CompileError::Lex { pos, .. } => assert_eq!(pos.line, 2),
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        lex_err("#define F(x) x"),
        CompileError::Lex { .. }
    ));
}

// --------------------------------------------------------- preprocessor

#[test]
fn include_is_spliced_and_positions_are_per_file() {
    let f = files(&[("util", "int a;\nint b;\n")]);
    let p = program_with("#include \"util\"\nint c;\n", &f).unwrap();
    let names: Vec<_> = p
        .items
        .iter()
        .map(|i| match i {
            Item::Var(v) => (v.declarators[0].name.clone(), v.pos.clone()),
            _ => panic!(),
        })
        .collect();
    let pos = |file: &str, line| Pos {
        file: file.into(),
        line,
    };
    assert_eq!(names[0], ("a".into(), pos("util", 1)));
    assert_eq!(names[1], ("b".into(), pos("util", 2)));
    assert_eq!(names[2], ("c".into(), pos("main", 2)));
}

#[test]
fn include_name_is_lowercased_and_nss_stripped() {
    let f = files(&[("k_inc_x", "int a;\n")]);
    program_with("#include \"K_INC_X\"\n", &f).unwrap();
    program_with("#include \"K_Inc_X.nss\"\n", &f).unwrap();
}

#[test]
fn include_once() {
    let f = files(&[("a", "#include \"b\"\nint a;\n"), ("b", "int b;\n")]);
    let p = program_with(
        "#include \"a\"\n#include \"b\"\n#include \"a\"\nint m;\n",
        &f,
    )
    .unwrap();
    assert_eq!(p.items.len(), 3);
}

#[test]
fn include_cycle_terminates() {
    let f = files(&[
        ("a", "#include \"b\"\nint a;\n"),
        ("b", "#include \"a\"\nint b;\n"),
    ]);
    let p = program_with("#include \"a\"\n#include \"main\"\n", &f).unwrap();
    assert_eq!(p.items.len(), 2);
}

#[test]
fn include_depth_limit() {
    let mut f = Files::new();
    for i in 0..60 {
        f.insert(
            format!("f{i}"),
            format!("#include \"f{}\"\n", i + 1).into_bytes(),
        );
    }
    f.insert("f60".into(), b"int z;\n".to_vec());
    let e = program_with("#include \"f0\"\n", &f).expect_err("deep");
    assert!(matches!(e, CompileError::Limit(_)), "{e:?}");
}

#[test]
fn include_missing_reports_position() {
    let f = files(&[("a", "int x;\n\n#include \"nothere\"\n")]);
    let e = program_with("#include \"a\"\n", &f).expect_err("missing");
    assert_eq!(
        e,
        CompileError::IncludeNotFound {
            pos: Pos {
                file: "a".into(),
                line: 3
            },
            name: "nothere".into()
        }
    );
}

#[test]
fn include_nwscript_is_skipped() {
    let p = program_with("#include \"nwscript\"\nint a;\n", &Files::new()).unwrap();
    assert_eq!(p.items.len(), 1);
}

#[test]
fn include_inside_comment_or_string_is_ignored() {
    let src = "/*\n#include \"missing\"\n*/\nstring s = \"x\n#include \\\"missing\\\"\n\";\n// #include \"missing\"\n";
    program_with(src, &Files::new()).unwrap();
}

#[test]
fn include_malformed() {
    for s in [
        "#include foo\n",
        "#include \"foo\n",
        "#include \"\"\n",
        "#include \"a\" b\n",
    ] {
        let e = pre::preprocess(s.as_bytes(), "m", &NoIncludes).expect_err(s);
        assert!(matches!(e, CompileError::Preprocess { .. }), "{s}: {e:?}");
    }
}

#[test]
fn include_indented_and_trailing_comment() {
    let f = files(&[("a", "int a;\n")]);
    program_with("  \t#include \"a\" // note\n", &f).unwrap();
}

#[test]
fn error_positions_across_includes() {
    let f = files(&[("inc", "int a;\nint = ;\n")]);
    let e = program_with("#include \"inc\"\nint c;\n", &f).expect_err("syntax");
    match e {
        CompileError::Parse { pos, .. } => {
            assert_eq!(pos.file, "inc");
            assert_eq!(pos.line, 2);
        }
        other => panic!("{other:?}"),
    }
    let e = program_with("int c;\n#include \"inc\"\n", &f).expect_err("syntax");
    assert!(matches!(e, CompileError::Parse { .. }));
    // The main file's line numbers continue after the include line.
    let f = files(&[("inc", "int a;\n")]);
    let e = program_with("#include \"inc\"\n\nint = ;\n", &f).expect_err("syntax");
    match e {
        CompileError::Parse { pos, .. } => assert_eq!((pos.file.as_str(), pos.line), ("main", 3)),
        other => panic!("{other:?}"),
    }
}

#[test]
fn unit_size_limit() {
    let big = vec![b'a'; 17 * 1024 * 1024];
    let e = pre::preprocess(&big, "m", &NoIncludes).expect_err("big");
    assert!(matches!(e, CompileError::Limit(_)));
}

// ---------------------------------------------------------------- parser

#[test]
fn parse_globals_and_structs() {
    let p = prog(
        "const int MAX = 5;\nint g;\nfloat a = 1.0, b;\nstruct Pt { float x; float y, z; int n; };\nstruct Pt origin;\nPt other;\n",
    );
    assert_eq!(p.items.len(), 6);
    match &p.items[0] {
        Item::Var(v) => {
            assert!(v.is_const);
            assert_eq!(v.ty, Type::Int);
        }
        o => panic!("{o:?}"),
    }
    match &p.items[2] {
        Item::Var(v) => assert_eq!(v.declarators.len(), 2),
        o => panic!("{o:?}"),
    }
    match &p.items[3] {
        Item::Struct(s) => {
            assert_eq!(s.name, "Pt");
            let n: Vec<_> = s.fields.iter().map(|f| f.name.as_str()).collect();
            assert_eq!(n, ["x", "y", "z", "n"]);
            assert_eq!(s.fields[2].ty, Type::Float);
        }
        o => panic!("{o:?}"),
    }
    for i in [4, 5] {
        match &p.items[i] {
            Item::Var(v) => assert_eq!(v.ty, Type::Struct("Pt".into())),
            o => panic!("{o:?}"),
        }
    }
}

#[test]
fn parse_function_forms() {
    let p = prog(
        "void f(int a, float b = 2.0);\nint g(int, string s);\nvoid h(void);\nstruct S k(struct S s) { return s; }\nvoid main() {}\nint StartingConditional() { return TRUE; }",
    );
    let fns: Vec<&Function> = p
        .items
        .iter()
        .map(|i| match i {
            Item::Function(f) => f,
            o => panic!("{o:?}"),
        })
        .collect();
    assert!(fns[0].body.is_none());
    assert_eq!(fns[0].params.len(), 2);
    assert_eq!(
        fns[0].params[1].default.as_ref().map(sx).as_deref(),
        Some("2.0f")
    );
    assert_eq!(fns[1].params[0].name, None);
    assert_eq!(fns[1].params[1].name.as_deref(), Some("s"));
    assert!(fns[2].params.is_empty());
    assert_eq!(fns[3].ret, Type::Struct("S".into()));
    assert!(fns[4].body.is_some());
    assert_eq!(fns[5].name, "StartingConditional");
}

#[test]
fn parse_action_param_and_engine_types() {
    let p = prog(
        "void Delay(float f, action a);\nvoid m(effect e, event v, location l, talent t, itemproperty i, object o, vector w) {}",
    );
    assert_eq!(p.items.len(), 2);
}

#[test]
fn parse_local_declarations() {
    let s =
        body("int a = 1, b; const float f = 2.0; struct Pt p; Pt q; vector v = [1.0, 2.0, 3.0];");
    assert_eq!(s.len(), 5);
    match &s[0].kind {
        StmtKind::Decl(d) => {
            assert_eq!(d.declarators.len(), 2);
            assert!(d.declarators[1].init.is_none());
        }
        o => panic!("{o:?}"),
    }
    match &s[1].kind {
        StmtKind::Decl(d) => assert!(d.is_const),
        o => panic!("{o:?}"),
    }
    match &s[3].kind {
        StmtKind::Decl(d) => assert_eq!(d.ty, Type::Struct("Pt".into())),
        o => panic!("{o:?}"),
    }
    match &s[4].kind {
        StmtKind::Decl(d) => {
            assert_eq!(
                sx(d.declarators[0].init.as_ref().unwrap()),
                "[1.0f 2.0f 3.0f]"
            );
        }
        o => panic!("{o:?}"),
    }
}

#[test]
fn parse_if_else_chain() {
    let s = body("if (a) x = 1; else if (b) { x = 2; } else x = 3;");
    match &s[0].kind {
        StmtKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            assert_eq!(sx(cond), "a");
            assert!(matches!(then_branch.kind, StmtKind::Expr(_)));
            let e = else_branch.as_ref().expect("else");
            match &e.kind {
                StmtKind::If {
                    then_branch,
                    else_branch,
                    ..
                } => {
                    assert!(matches!(then_branch.kind, StmtKind::Block(_)));
                    assert!(else_branch.is_some());
                }
                o => panic!("{o:?}"),
            }
        }
        o => panic!("{o:?}"),
    }
}

#[test]
fn parse_dangling_else_binds_to_nearest_if() {
    let s = body("if (a) if (b) x = 1; else x = 2;");
    match &s[0].kind {
        StmtKind::If {
            then_branch,
            else_branch,
            ..
        } => {
            assert!(else_branch.is_none());
            assert!(matches!(
                &then_branch.kind,
                StmtKind::If {
                    else_branch: Some(_),
                    ..
                }
            ));
        }
        o => panic!("{o:?}"),
    }
}

#[test]
fn parse_loops() {
    let s = body(
        "while (i < 3) i++; do { i--; } while (i > 0); for (int j = 0; j < 3; j++) { } for (;;) break; for (i = 0; ; ) continue;",
    );
    assert!(matches!(s[0].kind, StmtKind::While { .. }));
    assert!(matches!(s[1].kind, StmtKind::DoWhile { .. }));
    match &s[2].kind {
        StmtKind::For {
            init, cond, step, ..
        } => {
            assert!(matches!(init, Some(ForInit::Decl(_))));
            assert!(cond.is_some() && step.is_some());
        }
        o => panic!("{o:?}"),
    }
    match &s[3].kind {
        StmtKind::For {
            init,
            cond,
            step,
            body,
        } => {
            assert!(init.is_none() && cond.is_none() && step.is_none());
            assert!(matches!(body.kind, StmtKind::Break));
        }
        o => panic!("{o:?}"),
    }
    match &s[4].kind {
        StmtKind::For {
            init, cond, step, ..
        } => {
            assert!(matches!(init, Some(ForInit::Expr(_))));
            assert!(cond.is_none() && step.is_none());
        }
        o => panic!("{o:?}"),
    }
}

#[test]
fn parse_switch_with_fallthrough() {
    let s = body("switch (x) { case 1: case 2: y = 1; break; case 3: y = 2; default: y = 3; }");
    match &s[0].kind {
        StmtKind::Switch {
            scrutinee,
            sections,
        } => {
            assert_eq!(sx(scrutinee), "x");
            assert_eq!(sections.len(), 3);
            assert_eq!(sections[0].labels.len(), 2);
            assert_eq!(sections[0].stmts.len(), 2);
            assert!(sections[2].labels[0].value.is_none());
            assert_eq!(sections[1].stmts.len(), 1);
        }
        o => panic!("{o:?}"),
    }
}

#[test]
fn parse_empty_switch_and_label_only_tail() {
    let s = body("switch (x) { } switch (y) { case 1: }");
    assert_eq!(s.len(), 2);
}

#[test]
fn parse_switch_statement_before_label_is_error() {
    assert!(matches!(
        parse_err("void m() { switch (x) { y = 1; case 1: ; } }"),
        CompileError::Parse { .. }
    ));
}

#[test]
fn parse_misc_statements() {
    let s = body(";  { int a; } return; return 1 + 2;");
    assert!(matches!(s[0].kind, StmtKind::Empty));
    assert!(matches!(s[1].kind, StmtKind::Block(_)));
    assert!(matches!(s[2].kind, StmtKind::Return(None)));
    assert!(matches!(s[3].kind, StmtKind::Return(Some(_))));
}

#[test]
fn precedence_arithmetic() {
    assert_eq!(expr("a + b * c"), "(Add a (Mul b c))");
    assert_eq!(expr("a * b + c"), "(Add (Mul a b) c)");
    assert_eq!(expr("a - b - c"), "(Sub (Sub a b) c)");
    assert_eq!(expr("a / b % c"), "(Mod (Div a b) c)");
    assert_eq!(expr("(a + b) * c"), "(Mul (Add a b) c)");
}

#[test]
fn precedence_shifts_comparison_equality() {
    assert_eq!(expr("a << b + c"), "(Shl a (Add b c))");
    assert_eq!(expr("a < b << c"), "(Lt a (Shl b c))");
    assert_eq!(expr("a == b < c"), "(Eq a (Lt b c))");
    assert_eq!(expr("a >>> b >> c"), "(Shr (UShr a b) c)");
    assert_eq!(expr("a != b == c"), "(Eq (Ne a b) c)");
}

#[test]
fn precedence_bitwise_and_logic() {
    assert_eq!(expr("a | b ^ c & d"), "(BitOr a (BitXor b (BitAnd c d)))");
    assert_eq!(expr("a == b & c"), "(BitAnd (Eq a b) c)");
    assert_eq!(expr("a || b && c"), "(Or a (And b c))");
    assert_eq!(expr("a && b | c"), "(And a (BitOr b c))");
    assert_eq!(expr("a || b || c"), "(Or (Or a b) c)");
}

#[test]
fn precedence_unary_and_postfix() {
    assert_eq!(expr("-a * b"), "(Mul (Neg a) b)");
    assert_eq!(expr("!a && b"), "(And (Not a) b)");
    assert_eq!(expr("~a + 1"), "(Add (BitNot a) 1)");
    assert_eq!(expr("- -a"), "(Neg (Neg a))");
    assert_eq!(expr("-a.x"), "(Neg a.x)");
    assert_eq!(expr("a++ + ++b"), "(Add (Incpost a) (Incpre b))");
    assert_eq!(expr("a-- - --b"), "(Sub (Decpost a) (Decpre b))");
    assert_eq!(expr("GetPosition(o).x * 2"), "(Mul GetPosition(o).x 2)");
}

#[test]
fn unary_minus_is_not_folded_into_literals() {
    assert_eq!(expr("-5"), "(Neg 5)");
    assert_eq!(expr("-2147483648"), format!("(Neg {})", i32::MIN));
}

#[test]
fn precedence_ternary_and_assignment() {
    assert_eq!(expr("a ? b : c"), "(? a b c)");
    assert_eq!(expr("a ? b : c ? d : e"), "(? a b (? c d e))");
    assert_eq!(expr("a || b ? c : d"), "(? (Or a b) c d)");
    assert_eq!(expr("x = a ? b : c"), "(Assign= x (? a b c))");
    assert_eq!(expr("a = b = c"), "(Assign= a (Assign= b c))");
    assert_eq!(expr("a += b -= 1"), "(Add= a (Sub= b 1))");
    assert_eq!(expr("a = b + c * d"), "(Assign= a (Add b (Mul c d)))");
}

#[test]
fn all_assignment_operators() {
    let want = [
        ("=", "Assign"),
        ("+=", "Add"),
        ("-=", "Sub"),
        ("*=", "Mul"),
        ("/=", "Div"),
        ("%=", "Mod"),
        ("&=", "And"),
        ("|=", "Or"),
        ("^=", "Xor"),
        ("<<=", "Shl"),
        (">>=", "Shr"),
        (">>>=", "UShr"),
    ];
    for (tok, name) in want {
        assert_eq!(expr(&format!("a {tok} 1")), format!("({name}= a 1)"));
    }
    assert_eq!(AssignOp::Add.binop(), Some(BinOp::Add));
    assert_eq!(AssignOp::Assign.binop(), None);
}

#[test]
fn field_access_and_vector_components() {
    assert_eq!(expr("a.b.c = 1"), "(Assign= a.b.c 1)");
    assert_eq!(expr("v.x += 1.0"), "(Add= v.x 1.0f)");
    assert_eq!(expr("s.n++"), "(Incpost s.n)");
}

#[test]
fn calls_and_literals() {
    assert_eq!(expr("f()"), "f()");
    assert_eq!(expr("f(1, \"s\", g(2))"), "f(1 \"s\" g(2))");
    assert_eq!(expr("[1.0, -2.0, x]"), "[1.0f (Neg 2.0f) x]");
    assert_eq!(
        expr("OBJECT_SELF == OBJECT_INVALID"),
        "(Eq OBJECT_SELF OBJECT_INVALID)"
    );
    assert_eq!(
        expr("DelayCommand(1.0, SomeCall(1))"),
        "DelayCommand(1.0f SomeCall(1))"
    );
}

#[test]
fn invalid_assignment_targets() {
    for s in [
        "1 = 2;",
        "a + b = c;",
        "f() = 1;",
        "-a = 1;",
        "++1;",
        "(a + 1)++;",
    ] {
        assert!(
            matches!(
                parse_err(&format!("void m() {{ {s} }}")),
                CompileError::Parse { .. }
            ),
            "{s}"
        );
    }
}

#[test]
fn syntax_errors_have_positions() {
    let e = parse_err("void m() {\n  int a = ;\n}");
    match e {
        CompileError::Parse { pos, msg } => {
            assert_eq!(pos.line, 2);
            assert!(msg.contains("expression"), "{msg}");
        }
        other => panic!("{other:?}"),
    }
    for s in [
        "void m() {",
        "void m() { if (a }",
        "void m() { a }",
        "int;",
        "void m() { else x; }",
        "void m() { do x; }",
        "struct S { int a };",
        "void m() { case 1: }",
        "void",
        "}",
    ] {
        assert!(
            matches!(parse_err(s), CompileError::Parse { .. }),
            "{s}: {:?}",
            parse_err(s)
        );
    }
}

#[test]
fn positions_are_recorded() {
    let p = prog("\n\nvoid main() {\n  int a;\n\n  a = 1;\n}\n");
    match &p.items[0] {
        Item::Function(f) => {
            assert_eq!(f.pos.line, 3);
            let b = f.body.as_ref().unwrap();
            assert_eq!(b.stmts[0].pos.line, 4);
            assert_eq!(b.stmts[1].pos.line, 6);
        }
        o => panic!("{o:?}"),
    }
}

#[test]
fn deep_nesting_is_a_limit_not_a_crash() {
    // Unoptimised code (the merge gate's) needs more than a test thread's 2 MB to reach
    // the limit; optimised code fits in 1 MB.
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(deep_nesting_is_refused)
        .expect("spawn")
        .join()
        .expect("deep nesting is refused");
}

fn deep_nesting_is_refused() {
    let src = format!(
        "void m() {{ int a = {}1{}; }}",
        "(".repeat(5000),
        ")".repeat(5000)
    );
    assert!(matches!(parse_err(&src), CompileError::Limit(_)));
    let src = format!("void m() {{ {} }}", "{".repeat(5000));
    assert!(matches!(parse_err(&src), CompileError::Limit(_)));
    let src = format!("void m() {{ int a = {}1; }}", "-".repeat(100_000));
    assert!(matches!(parse_err(&src), CompileError::Limit(_)));
}

#[test]
fn long_but_flat_programs_parse() {
    let mut s = String::from("void m() { int a = 0;\n");
    for i in 0..2000 {
        s.push_str(&format!("a = a + {i};\n"));
    }
    s.push('}');
    assert_eq!(prog(&s).items.len(), 1);
    let chain = format!("void m() {{ int a = {}; }}", vec!["1"; 3000].join(" + "));
    assert_eq!(prog(&chain).items.len(), 1);
}

#[test]
fn realistic_script_parses() {
    let src = r#"
// A synthetic script
#include "util"
#define LIMIT 3
const int MAXN = 10;
struct Pair { int a; float b; };
int Twice(int n) { return n * 2; }
void main()
{
    int i;
    struct Pair p;
    p.a = 1;
    for (i = 0; i < LIMIT; i++)
    {
        if (i % 2 == 0 && p.a != 0) continue;
        switch (i) { case 0: p.a += Twice(i); break; default: break; }
    }
    string s = "done\n";
    vector v = [0.0, 1.0, 2.0];
    v.x = 3.5f;
    int j = (i > 1) ? 1 : 0;
    DelayCommand(1.0, DoIt(j));
}
"#;
    let f = files(&[("util", "void DoIt(int x);\n")]);
    let p = program_with(src, &f).unwrap();
    assert_eq!(p.items.len(), 5);
}
