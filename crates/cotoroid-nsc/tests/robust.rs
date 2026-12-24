// SPDX-License-Identifier: GPL-3.0-or-later
//! The front end never panics, whatever the input.

use cotoroid_nsc::{NoIncludes, lex, parse, pre};
use proptest::prelude::*;
use std::collections::BTreeMap;

fn run(bytes: &[u8]) {
    let mut inc: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    inc.insert(
        "inc".into(),
        b"int g; void h(int a);\n#include \"inc\"\n".to_vec(),
    );
    if let Ok(unit) = pre::preprocess(bytes, "t", &inc)
        && let Ok(toks) = lex::lex(&unit)
    {
        let _ = parse::parse(&toks);
    }
    let _ = pre::preprocess(bytes, "t", &NoIncludes);
}

const WORDS: &[&str] = &[
    "int",
    "float",
    "string",
    "object",
    "void",
    "vector",
    "struct",
    "const",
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
    "a",
    "b",
    "main",
    "1",
    "2.5",
    "0x10",
    "\"s\"",
    "{",
    "}",
    "(",
    ")",
    "[",
    "]",
    ";",
    ",",
    ":",
    "?",
    ".",
    "=",
    "+",
    "-",
    "*",
    "/",
    "%",
    "==",
    "!=",
    "<",
    ">",
    "<=",
    ">=",
    "&&",
    "||",
    "!",
    "&",
    "|",
    "^",
    "~",
    "<<",
    ">>",
    ">>>",
    "++",
    "--",
    "+=",
    ">>>=",
    "#include \"inc\"\n",
    "#define A 1\n",
    "// c\n",
    "/* c */",
    "\n",
];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn random_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..400)) {
        run(&bytes);
    }

    #[test]
    fn random_token_soup_never_panics(
        words in proptest::collection::vec(proptest::sample::select(WORDS), 0..120)
    ) {
        let src = words.join(" ");
        run(src.as_bytes());
        run(format!("void main() {{ {src} }}").as_bytes());
    }
}
