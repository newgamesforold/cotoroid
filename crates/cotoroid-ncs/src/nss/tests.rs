// SPDX-License-Identifier: GPL-3.0-or-later

//! Unit tests for the `nwscript.nss` declaration parser (synthetic input only).

use super::*;

fn err(src: &[u8]) -> NssError {
    parse(src).unwrap_err()
}

#[test]
fn empty_input_is_valid_and_empty() {
    assert_eq!(parse(b"").unwrap(), NssFile::default());
    assert_eq!(
        parse(b"   \r\n\t\n// only a comment\r\n").unwrap(),
        NssFile::default()
    );
}

#[test]
fn unterminated_string() {
    let e = err(b"int OK = 1;\nstring S = \"abc;\nint T = 2;\n");
    assert_eq!(e, NssError::UnterminatedString { line: 2 });
    assert_eq!(e.line(), Some(2));
    assert_eq!(e.kind(), "UnterminatedString");
    // At end of input with no newline.
    assert_eq!(
        err(b"string S = \"abc"),
        NssError::UnterminatedString { line: 1 }
    );
    // Backslash at end of input.
    assert_eq!(
        err(b"string S = \"abc\\"),
        NssError::UnterminatedString { line: 1 }
    );
}

#[test]
fn unexpected_eof_mid_prototype() {
    assert!(matches!(
        err(b"int Foo(int a,"),
        NssError::UnexpectedEof { line: 1, .. }
    ));
    assert!(matches!(
        err(b"int Foo(int a"),
        NssError::UnexpectedEof { .. }
    ));
    assert!(matches!(
        err(b"int Foo(int a = "),
        NssError::UnexpectedEof { .. }
    ));
    assert!(matches!(err(b"int Foo("), NssError::UnexpectedEof { .. }));
    assert!(matches!(
        err(b"int Foo(int a)"),
        NssError::UnexpectedEof { .. }
    ));
    assert!(matches!(err(b"int Foo"), NssError::UnexpectedEof { .. }));
    assert!(matches!(err(b"int"), NssError::UnexpectedEof { .. }));
    assert!(matches!(err(b"int A ="), NssError::UnexpectedEof { .. }));
    assert!(matches!(
        err(b"vector V = [1.0, 2.0"),
        NssError::UnexpectedEof { .. }
    ));
}

#[test]
fn missing_semicolon() {
    let e = err(b"int A = 1\nint B = 2;\n");
    assert!(matches!(e, NssError::UnexpectedToken { line: 2, .. }));
    let e = err(b"int Foo(int a)\nint B = 2;\n");
    assert!(matches!(e, NssError::UnexpectedToken { line: 2, .. }));
    // Message names the kind of token, not its text.
    assert!(e.to_string().contains("identifier"));
}

#[test]
fn bad_numbers() {
    for src in [
        "int A = 12abc;",
        "int A = 99999999999;",
        "int A = -2147483649;",
        "float F = 1.2.3;",
        "int A = 0x;",
        "int A = 0x1FFFFFFFF;",
        "int A = 0xZZ;",
        "float F = 1e999;",
        "float F = 1.0ff;",
        "int A = 1_0;",
    ] {
        assert_eq!(
            err(src.as_bytes()),
            NssError::BadNumber { line: 1 },
            "{src}"
        );
    }
    // A very long digit run is rejected without being parsed.
    let long = format!("int A = {};", "9".repeat(500));
    assert_eq!(err(long.as_bytes()), NssError::BadNumber { line: 1 });
}

#[test]
fn number_forms() {
    let f = parse(
        b"int A = -2147483648;\nint B = 2147483647;\nint C = 0xFF;\nint D = 0XFFFFFFFF;\n\
          float E = 1e-3;\nfloat F = -.5;\nfloat G = 7.;\nfloat H = 2f;\nfloat I = 1.5F;\n\
          vector V = [1,2,3];\nvector W = [-1.5, .5, 2f];\n",
    )
    .unwrap();
    let v: Vec<&ConstValue> = f.constants.iter().map(|c| &c.value).collect();
    assert_eq!(v[0], &ConstValue::Int(i32::MIN));
    assert_eq!(v[1], &ConstValue::Int(i32::MAX));
    assert_eq!(v[2], &ConstValue::Int(255));
    assert_eq!(v[3], &ConstValue::Int(-1));
    assert_eq!(v[4], &ConstValue::Float(0.001));
    assert_eq!(v[5], &ConstValue::Float(-0.5));
    assert_eq!(v[6], &ConstValue::Float(7.0));
    assert_eq!(v[7], &ConstValue::Float(2.0));
    assert_eq!(v[8], &ConstValue::Float(1.5));
    assert_eq!(v[9], &ConstValue::Vector([1.0, 2.0, 3.0]));
    assert_eq!(v[10], &ConstValue::Vector([-1.5, 0.5, 2.0]));
}

#[test]
fn duplicate_routine() {
    let e = err(b"void A();\nint B(int a);\nvoid A(int x);\n");
    assert_eq!(
        e,
        NssError::DuplicateRoutine {
            line: 3,
            name: "A".to_owned()
        }
    );
}

#[test]
fn duplicate_constant() {
    let e = err(b"int A = 1;\nint B = 2;\nfloat A = 3.0;\n");
    assert_eq!(
        e,
        NssError::DuplicateConstant {
            line: 3,
            name: "A".to_owned()
        }
    );
}

#[test]
fn constant_and_routine_namespaces_are_separate() {
    let f = parse(b"int A = 1;\nvoid A();\n").unwrap();
    assert_eq!(f.constants.len(), 1);
    assert_eq!(f.routines.len(), 1);
}

#[test]
fn param_limit() {
    let make = |n: usize| {
        let params: Vec<String> = (0..n).map(|i| format!("int p{i}")).collect();
        format!("void F({});", params.join(", "))
    };
    let ok = parse(make(MAX_PARAMS).as_bytes()).unwrap();
    assert_eq!(ok.routines[0].params.len(), MAX_PARAMS);
    let e = err(make(MAX_PARAMS + 1).as_bytes());
    assert_eq!(
        e,
        NssError::TooManyParams {
            line: 1,
            name: "F".to_owned()
        }
    );
}

#[test]
fn routine_limit() {
    let make = |n: usize| {
        let mut s = String::new();
        for i in 0..n {
            s.push_str(&format!("void F{i}();\n"));
        }
        s
    };
    let ok = parse(make(MAX_ROUTINES).as_bytes()).unwrap();
    assert_eq!(ok.routines.len(), MAX_ROUTINES);
    assert_eq!(ok.routines[MAX_ROUTINES - 1].id, 65_534);
    let e = err(make(MAX_ROUTINES + 1).as_bytes());
    assert_eq!(
        e,
        NssError::TooManyRoutines {
            line: MAX_ROUTINES + 1
        }
    );
}

#[test]
fn input_too_large() {
    let big = vec![b' '; MAX_INPUT_BYTES + 1];
    let e = err(&big);
    assert_eq!(
        e,
        NssError::InputTooLarge {
            len: MAX_INPUT_BYTES + 1,
            limit: MAX_INPUT_BYTES
        }
    );
    assert_eq!(e.line(), None);
    // Exactly at the limit is fine.
    let ok = vec![b' '; MAX_INPUT_BYTES];
    assert!(parse(&ok).is_ok());
}

#[test]
fn garbage_bytes_are_errors_not_panics() {
    let all: Vec<u8> = (0..=255u8).collect();
    assert!(parse(&all).is_err());
    assert!(parse(&[0xff, 0xfe, 0x00, 0x01]).is_err());
    assert!(parse(b"\x00").is_err());
    assert!(parse(b"@").is_err());
    assert!(parse(b"}{").is_err());
    assert_eq!(
        err(b"int A = @;"),
        NssError::UnexpectedChar {
            line: 1,
            byte: b'@'
        }
    );
}

#[test]
fn comments_may_contain_any_bytes() {
    let mut src = b"// caf\xe9 \xff\xfe \x00 junk\nint A = 1; // \x80\x81\n".to_vec();
    src.extend_from_slice(b"/* \xc3\x28 */ int B = 2;\n");
    let f = parse(&src).unwrap();
    assert_eq!(f.constants.len(), 2);
    // String literals may hold high bytes as Latin-1 characters.
    let f = parse(b"string S = \"caf\xe9\";").unwrap();
    assert_eq!(
        f.constants[0].value,
        ConstValue::Str("caf\u{e9}".to_owned())
    );
}

#[test]
fn block_comments() {
    let f = parse(b"/* a */ int A /* b */ = /* c */ 1 /* d */ ;\n/**/int B=2;/***/").unwrap();
    assert_eq!(f.constants.len(), 2);
    assert_eq!(
        err(b"int A = 1;\n/* never closed\n\n"),
        NssError::UnterminatedComment { line: 2 }
    );
    // Line numbers keep counting through block comments.
    assert!(matches!(
        err(b"/* one\ntwo\nthree */ int A = ;"),
        NssError::UnexpectedToken { line: 3, .. }
    ));
}

#[test]
fn preprocessor_lines_are_ignored_only_at_line_start() {
    let f =
        parse(b"#define X 1\n   # anything at all ] [ \" unbalanced\n\tint A = 1;\n#x").unwrap();
    assert_eq!(f.constants.len(), 1);
    assert_eq!(
        err(b"int A = 1; #define X 2\n"),
        NssError::UnexpectedChar {
            line: 1,
            byte: b'#'
        }
    );
}

#[test]
fn line_numbers_with_crlf() {
    let e = err(b"int A = 1;\r\nint B = 2;\r\nint C = ;\r\n");
    assert!(matches!(e, NssError::UnexpectedToken { line: 3, .. }));
}

#[test]
fn string_escapes_and_limits() {
    let f = parse(br#"string S = "a\"b\\c\nd\te\q";"#).unwrap();
    assert_eq!(
        f.constants[0].value,
        ConstValue::Str("a\"b\\c\nd\te\\q".to_owned())
    );
    let ok = format!("string S = \"{}\";", "x".repeat(MAX_STRING_LEN));
    assert!(parse(ok.as_bytes()).is_ok());
    let long = format!("string S = \"{}\";", "x".repeat(MAX_STRING_LEN + 1));
    assert_eq!(err(long.as_bytes()), NssError::StringTooLong { line: 1 });
}

#[test]
fn identifier_limit() {
    let ok = format!("int {} = 1;", "a".repeat(MAX_IDENT_LEN));
    assert!(parse(ok.as_bytes()).is_ok());
    let long = format!("int {} = 1;", "a".repeat(MAX_IDENT_LEN + 1));
    assert_eq!(
        err(long.as_bytes()),
        NssError::IdentifierTooLong { line: 1 }
    );
}

#[test]
fn grammar_errors() {
    // Not a type keyword.
    assert!(matches!(
        err(b"foo Bar = 1;"),
        NssError::UnexpectedToken { line: 1, .. }
    ));
    // Neither `=` nor `(` after the name.
    assert!(matches!(
        err(b"int Bar;"),
        NssError::UnexpectedToken { line: 1, .. }
    ));
    // Function bodies are not part of the subset.
    assert!(matches!(
        err(b"void F() { }"),
        NssError::UnexpectedChar { .. } | NssError::UnexpectedToken { .. }
    ));
    // `void` cannot be a constant or parameter type.
    assert!(matches!(
        err(b"void V = 1;"),
        NssError::InvalidType {
            ty: NssType::Void,
            ..
        }
    ));
    assert!(matches!(
        err(b"void F(void);"),
        NssError::InvalidType {
            ty: NssType::Void,
            ..
        }
    ));
    assert!(matches!(
        err(b"void F(int);"),
        NssError::UnexpectedToken { .. }
    ));
    // Engine types cannot be constants.
    assert!(matches!(
        err(b"effect E = 1;"),
        NssError::InvalidType {
            ty: NssType::Effect,
            ..
        }
    ));
    // Trailing comma, missing comma, bad vector.
    assert!(matches!(
        err(b"void F(int a,);"),
        NssError::UnexpectedToken { .. }
    ));
    assert!(matches!(
        err(b"void F(int a int b);"),
        NssError::UnexpectedToken { .. }
    ));
    assert!(matches!(
        err(b"vector V = [1.0 2.0 3.0];"),
        NssError::UnexpectedToken { .. }
    ));
    assert!(matches!(
        err(b"vector V = [A, B, C];"),
        NssError::UnexpectedToken { .. }
    ));
    assert!(matches!(
        err(b"int A = ;"),
        NssError::UnexpectedToken { .. }
    ));
    assert!(matches!(
        err(b"int A = =;"),
        NssError::UnexpectedToken { .. }
    ));
    // Type keywords are lowercase only (apart from the two documented aliases).
    assert!(matches!(
        err(b"Int A = 1;"),
        NssError::UnexpectedToken { .. }
    ));
}

#[test]
fn empty_parameter_list_forms() {
    let f = parse(b"void A();\nvoid B( );\nvoid C(\n);\n").unwrap();
    assert!(f.routines.iter().all(|r| r.params.is_empty()));
}

#[test]
fn type_keywords_round_trip() {
    for ty in [
        NssType::Void,
        NssType::Int,
        NssType::Float,
        NssType::String,
        NssType::Object,
        NssType::Vector,
        NssType::Effect,
        NssType::Event,
        NssType::Location,
        NssType::Talent,
        NssType::Action,
    ] {
        assert_eq!(NssType::from_keyword(ty.keyword()), Some(ty));
        assert_eq!(ty.to_string().parse::<NssType>(), Ok(ty));
    }
    assert_eq!(NssType::from_keyword("Int"), None);
    assert_eq!("struct".parse::<NssType>(), Err(ParseNssTypeError));
}

#[test]
fn error_kind_names_never_include_source_text() {
    let e = err(b"int SecretLooking = 1;\nint SecretLooking = 2;");
    assert_eq!(e.kind(), "DuplicateConstant");
    assert_eq!(e.line(), Some(2));
}

#[test]
fn uppercase_type_aliases_are_accepted() {
    let f = parse(b"void Setter(INT nA, OBJECT_ID oB);\nINT Getter(OBJECT_ID oB);\nINT A = 1;\n")
        .unwrap();
    let setter = &f.routines[0];
    assert_eq!(setter.params[0].ty, NssType::Int);
    assert_eq!(setter.params[1].ty, NssType::Object);
    assert_eq!(setter.signature_string(), "void Setter(int, object)");
    assert_eq!(f.routines[1].ret, NssType::Int);
    assert_eq!(f.constants[0].ty, NssType::Int);
    // Other spellings stay errors.
    assert!(matches!(
        err(b"FLOAT F = 1.0;"),
        NssError::UnexpectedToken { .. }
    ));
    assert!(matches!(
        err(b"Object O = 1;"),
        NssError::UnexpectedToken { .. }
    ));
}
