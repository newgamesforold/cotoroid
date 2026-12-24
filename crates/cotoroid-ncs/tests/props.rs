// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Property tests: the parser never panics, and well-formed generated files
//! parse back to exactly the model they were generated from.

use cotoroid_ncs::{
    ActionRegistry, ConstValue, Constant, DefaultValue, NssFile, NssType, Param, Routine, parse,
};
use proptest::prelude::*;

const TOKEN_SOUP: &[&str] = &[
    "int",
    "float",
    "string",
    "object",
    "vector",
    "effect",
    "event",
    "location",
    "talent",
    "action",
    "void",
    "=",
    "(",
    ")",
    ",",
    ";",
    "[",
    "]",
    "\"",
    "\"txt\"",
    "//",
    "/*",
    "*/",
    "#",
    "#define",
    "-",
    ".",
    "0x",
    "1",
    "-2",
    "3.5",
    "1.0f",
    ".5",
    "Name",
    "OTHER",
    "_x",
    "\n",
    "\r\n",
    " ",
    "\t",
    "\\",
    "9999999999",
];

fn arb_type() -> impl Strategy<Value = NssType> {
    prop_oneof![
        Just(NssType::Int),
        Just(NssType::Float),
        Just(NssType::String),
        Just(NssType::Object),
        Just(NssType::Vector),
        Just(NssType::Effect),
        Just(NssType::Event),
        Just(NssType::Location),
        Just(NssType::Talent),
        Just(NssType::Action),
    ]
}

fn arb_ret() -> impl Strategy<Value = NssType> {
    prop_oneof![Just(NssType::Void), arb_type()]
}

fn arb_const_type() -> impl Strategy<Value = NssType> {
    prop_oneof![
        Just(NssType::Int),
        Just(NssType::Float),
        Just(NssType::String),
        Just(NssType::Object),
        Just(NssType::Vector),
    ]
}

/// Floats that print and parse back exactly: quarter steps.
fn arb_float() -> impl Strategy<Value = f32> {
    (-4000i32..4000).prop_map(|n| n as f32 / 4.0)
}

fn arb_string() -> impl Strategy<Value = String> {
    "[a-zA-Z0-9 _!.,-]{0,24}"
}

fn arb_ident_suffix() -> impl Strategy<Value = String> {
    "[A-Za-z0-9_]{0,12}"
}

#[derive(Debug, Clone)]
enum Lit {
    Int(i32),
    Float(f32),
    Str(String),
    Vector([f32; 3]),
    Ident(String),
}

fn arb_lit() -> impl Strategy<Value = Lit> {
    prop_oneof![
        any::<i32>().prop_map(Lit::Int),
        arb_float().prop_map(Lit::Float),
        arb_string().prop_map(Lit::Str),
        [arb_float(), arb_float(), arb_float()].prop_map(Lit::Vector),
        arb_ident_suffix().prop_map(|s| Lit::Ident(format!("K_{s}"))),
    ]
}

fn render_float(f: f32) -> String {
    format!("{f:?}")
}

fn render_lit(l: &Lit) -> String {
    match l {
        Lit::Int(v) => v.to_string(),
        Lit::Float(v) => render_float(*v),
        Lit::Str(s) => format!("\"{s}\""),
        Lit::Vector(v) => format!(
            "[{},{},{}]",
            render_float(v[0]),
            render_float(v[1]),
            render_float(v[2])
        ),
        Lit::Ident(s) => s.clone(),
    }
}

fn const_value(l: &Lit) -> ConstValue {
    match l {
        Lit::Int(v) => ConstValue::Int(*v),
        Lit::Float(v) => ConstValue::Float(*v),
        Lit::Str(v) => ConstValue::Str(v.clone()),
        Lit::Vector(v) => ConstValue::Vector(*v),
        Lit::Ident(v) => ConstValue::Ident(v.clone()),
    }
}

fn default_value(l: &Lit) -> DefaultValue {
    match l {
        Lit::Int(v) => DefaultValue::Int(*v),
        Lit::Float(v) => DefaultValue::Float(*v),
        Lit::Str(v) => DefaultValue::Str(v.clone()),
        Lit::Vector(v) => DefaultValue::Vector(*v),
        Lit::Ident(v) => DefaultValue::Ident(v.clone()),
    }
}

#[derive(Debug, Clone)]
struct GenRoutine {
    ret: NssType,
    suffix: String,
    params: Vec<(NssType, Option<Lit>)>,
}

#[derive(Debug, Clone)]
struct GenFile {
    constants: Vec<(NssType, String, Lit)>,
    /// Interleaving: for each routine, whether a constant is emitted first.
    routines: Vec<GenRoutine>,
    crlf: bool,
}

fn arb_routine() -> impl Strategy<Value = GenRoutine> {
    (
        arb_ret(),
        arb_ident_suffix(),
        prop::collection::vec((arb_type(), prop::option::of(arb_lit())), 0..8),
    )
        .prop_map(|(ret, suffix, params)| GenRoutine {
            ret,
            suffix,
            params,
        })
}

fn arb_file() -> impl Strategy<Value = GenFile> {
    (
        prop::collection::vec((arb_const_type(), arb_ident_suffix(), arb_lit()), 0..20),
        prop::collection::vec(arb_routine(), 0..30),
        any::<bool>(),
    )
        .prop_map(|(constants, routines, crlf)| GenFile {
            constants,
            routines,
            crlf,
        })
}

/// Render the generated file and the model the parser must produce for it.
fn render(file: &GenFile) -> (String, NssFile) {
    let nl = if file.crlf { "\r\n" } else { "\n" };
    let mut text = String::new();
    let mut model = NssFile::default();
    text.push_str("// generated");
    text.push_str(nl);
    text.push_str("#define GEN 1");
    text.push_str(nl);
    for (i, (ty, suffix, lit)) in file.constants.iter().enumerate() {
        let name = format!("C{i}_{suffix}");
        text.push_str(&format!("{ty} {name} = {}; // note{nl}", render_lit(lit)));
        model.constants.push(Constant {
            name,
            ty: *ty,
            value: const_value(lit),
        });
    }
    for (i, r) in file.routines.iter().enumerate() {
        let name = format!("R{i}_{}", r.suffix);
        let mut params = Vec::new();
        let mut rendered = Vec::new();
        for (j, (ty, default)) in r.params.iter().enumerate() {
            let pname = format!("p{j}");
            match default {
                Some(l) => rendered.push(format!("{ty} {pname} = {}", render_lit(l))),
                None => rendered.push(format!("{ty} {pname}")),
            }
            params.push(Param {
                ty: *ty,
                name: pname,
                default: default.as_ref().map(default_value),
            });
        }
        text.push_str(&format!("{} {name}({});{nl}", r.ret, rendered.join(", ")));
        model.routines.push(Routine {
            id: u16::try_from(i).unwrap(),
            name,
            ret: r.ret,
            params,
        });
    }
    (text, model)
}

fn arb_soup() -> impl Strategy<Value = String> {
    prop::collection::vec(prop::sample::select(TOKEN_SOUP), 0..120)
        .prop_map(|tokens| tokens.join(" "))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn parse_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..2048)) {
        let _ = parse(&bytes);
        let _ = ActionRegistry::from_nss_bytes(&bytes);
    }

    #[test]
    fn parse_never_panics_on_token_soup(soup in arb_soup()) {
        let _ = parse(soup.as_bytes());
        let reg = ActionRegistry::from_nss_bytes(soup.as_bytes());
        if let Ok(reg) = reg {
            for (i, r) in reg.routines().iter().enumerate() {
                prop_assert_eq!(usize::from(r.id), i);
            }
        }
    }

    #[test]
    fn parse_never_panics_on_mutated_valid_input(
        file in arb_file(),
        cuts in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 0..6),
    ) {
        let (text, _) = render(&file);
        let mut bytes = text.into_bytes();
        for (idx, byte) in cuts {
            if !bytes.is_empty() {
                let i = idx.index(bytes.len());
                bytes[i] = byte;
            }
        }
        let _ = parse(&bytes);
        // Truncations at every length of a prefix must not panic either.
        for cut in (0..bytes.len()).step_by(7) {
            let _ = parse(&bytes[..cut]);
        }
    }

    #[test]
    fn generated_file_parses_back_to_the_model(file in arb_file()) {
        let (text, model) = render(&file);
        let parsed = parse(text.as_bytes()).unwrap();
        prop_assert_eq!(&parsed, &model);
        for (i, r) in parsed.routines.iter().enumerate() {
            prop_assert_eq!(usize::from(r.id), i);
        }
        let reg = ActionRegistry::from_nss_bytes(text.as_bytes()).unwrap();
        prop_assert_eq!(reg.routines(), model.routines.as_slice());
        prop_assert_eq!(reg.constants(), model.constants.as_slice());
        for r in &model.routines {
            prop_assert_eq!(reg.routine_by_name(&r.name), Some(r));
        }
    }
}
