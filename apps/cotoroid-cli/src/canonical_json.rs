// SPDX-License-Identifier: GPL-3.0-or-later

//! Canonical JSON dumps of 2DA and GFF models.
//!
//! The text is byte-for-byte reproducible by the PyKotor cross-check script
//! (`tooling/crosscheck/gff_2da_dump.py`), so that Rust and Python dumps can
//! be compared by hash. Rules:
//!
//! * compact (no whitespace), object keys in the fixed order shown below;
//! * strings are escaped like Python's `json.dumps(..., ensure_ascii=True)`:
//!   `\"`, `\\`, `\n`, `\r`, `\t`, `\b`, `\f`, other control characters and
//!   everything above U+007E as lowercase `\uXXXX`;
//! * floats and doubles are dumped as the lowercase hex of their IEEE bits
//!   (8 and 16 digits), so NaNs and signed zeros compare exactly;
//! * `VOID` data is lowercase hex;
//! * a missing StrRef is `-1`.
//!
//! GFF: `{"format":"gff","file_type":"UTC ","version":"V3.2","root":STRUCT}`,
//! `STRUCT = {"id":N,"fields":[{"label":"L","type":"byte","value":V},...]}`.
//!
//! 2DA: `{"format":"2da","columns":["A",...],"rows":[{"label":"0","cells":[null,"x"]},...]}`.

use std::fmt::Write as _;

use cotoroid_formats::gff::{Gff, LocString, Struct, Value};
use cotoroid_formats::twoda::TwoDa;

/// Append `s` as a JSON string literal.
fn push_string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ' '..='\u{7f}' => out.push(c),
            other => {
                // Everything left is a control character or non-ASCII; the
                // models only contain Basic Multilingual Plane characters.
                let mut units = [0u16; 2];
                for unit in other.encode_utf16(&mut units) {
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
        }
    }
    out.push('"');
}

fn push_hex(out: &mut String, bytes: &[u8]) {
    out.push('"');
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out.push('"');
}

fn push_f32(out: &mut String, v: f32) {
    let _ = write!(out, "\"{:08x}\"", v.to_bits());
}

fn push_locstring(out: &mut String, l: &LocString) {
    out.push_str("{\"strref\":");
    match l.strref {
        Some(s) => {
            let _ = write!(out, "{s}");
        }
        None => out.push_str("-1"),
    }
    out.push_str(",\"substrings\":[");
    for (i, s) in l.substrings.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, "{{\"id\":{},\"text\":", s.id);
        push_string(out, &s.text);
        out.push('}');
    }
    out.push_str("]}");
}

fn push_value(out: &mut String, v: &Value) {
    match v {
        Value::Byte(x) => {
            let _ = write!(out, "{x}");
        }
        Value::Char(x) => {
            let _ = write!(out, "{x}");
        }
        Value::Word(x) => {
            let _ = write!(out, "{x}");
        }
        Value::Short(x) => {
            let _ = write!(out, "{x}");
        }
        Value::Dword(x) | Value::StrRef(x) => {
            let _ = write!(out, "{x}");
        }
        Value::Int(x) => {
            let _ = write!(out, "{x}");
        }
        Value::Dword64(x) => {
            let _ = write!(out, "{x}");
        }
        Value::Int64(x) => {
            let _ = write!(out, "{x}");
        }
        Value::Float(x) => push_f32(out, *x),
        Value::Double(x) => {
            let _ = write!(out, "\"{:016x}\"", x.to_bits());
        }
        Value::ExoString(s) => push_string(out, s),
        Value::ResRef(r) => push_string(out, r.as_str()),
        Value::LocString(l) => push_locstring(out, l),
        Value::Void(b) => push_hex(out, b),
        Value::Struct(s) => push_struct(out, s),
        Value::List(items) => {
            out.push('[');
            for (i, s) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                push_struct(out, s);
            }
            out.push(']');
        }
        Value::Orientation(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                push_f32(out, *x);
            }
            out.push(']');
        }
        Value::Vector(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                push_f32(out, *x);
            }
            out.push(']');
        }
        // `Value` is non-exhaustive for downstream crates; this crate is
        // compiled against the version it ships with.
        _ => out.push_str("null"),
    }
}

fn push_struct(out: &mut String, s: &Struct) {
    let _ = write!(out, "{{\"id\":{},\"fields\":[", s.id);
    for (i, f) in s.fields.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"label\":");
        push_string(out, &f.label);
        let _ = write!(
            out,
            ",\"type\":\"{}\",\"value\":",
            f.value.field_type().name()
        );
        push_value(out, &f.value);
        out.push('}');
    }
    out.push_str("]}");
}

/// Canonical JSON of a parsed GFF.
#[must_use]
pub fn gff_to_json(g: &Gff) -> String {
    let mut out = String::new();
    out.push_str("{\"format\":\"gff\",\"file_type\":");
    push_string(&mut out, &g.file_type.to_text());
    out.push_str(",\"version\":\"V3.2\",\"root\":");
    push_struct(&mut out, &g.root);
    out.push('}');
    out
}

/// Canonical JSON of a parsed 2DA.
#[must_use]
pub fn twoda_to_json(t: &TwoDa) -> String {
    let mut out = String::new();
    out.push_str("{\"format\":\"2da\",\"columns\":[");
    for (i, c) in t.columns.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_string(&mut out, c);
    }
    out.push_str("],\"rows\":[");
    for (i, r) in t.rows.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"label\":");
        push_string(&mut out, &r.label);
        out.push_str(",\"cells\":[");
        for (j, c) in r.cells.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            match c {
                Some(s) => push_string(&mut out, s),
                None => out.push_str("null"),
            }
        }
        out.push_str("]}");
    }
    out.push_str("]}");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::gff::{FileType, LocSubstring, ResRef};

    #[test]
    fn string_escaping_matches_python_ensure_ascii() {
        let mut s = String::new();
        push_string(
            &mut s,
            "a\"b\\c\n\r\t\u{8}\u{c}\u{1}\u{7f}~\u{e9}\u{2019}\u{81}",
        );
        assert_eq!(
            s,
            "\"a\\\"b\\\\c\\n\\r\\t\\b\\f\\u0001\u{7f}~\\u00e9\\u2019\\u0081\""
        );
    }

    #[test]
    fn twoda_dump_shape() {
        let mut t = TwoDa::new(vec!["A".into(), "B".into()]);
        t.push_row(vec![None, Some("x".into())]);
        assert_eq!(
            twoda_to_json(&t),
            r#"{"format":"2da","columns":["A","B"],"rows":[{"label":"0","cells":[null,"x"]}]}"#
        );
    }

    #[test]
    fn gff_dump_shape_covers_value_forms() {
        let mut g = Gff::new(FileType::from_tag("TST ").unwrap());
        g.root.id = u32::MAX;
        g.root.push("b", Value::Byte(1));
        g.root.push("f", Value::Float(1.0));
        g.root.push("d", Value::Double(1.0));
        g.root.push("r", Value::ResRef(ResRef::new("AbC")));
        g.root.push("v", Value::Void(vec![0xab, 0x01]));
        g.root.push(
            "l",
            Value::LocString(LocString {
                strref: None,
                substrings: vec![LocSubstring {
                    id: 1,
                    text: "t".into(),
                }],
            }),
        );
        g.root.push("o", Value::Vector([1.0, 0.0, -0.0]));
        g.root.push("e", Value::List(vec![]));
        assert_eq!(
            gff_to_json(&g),
            concat!(
                r#"{"format":"gff","file_type":"TST ","version":"V3.2","root":{"id":4294967295,"fields":["#,
                r#"{"label":"b","type":"byte","value":1},"#,
                r#"{"label":"f","type":"float","value":"3f800000"},"#,
                r#"{"label":"d","type":"double","value":"3ff0000000000000"},"#,
                r#"{"label":"r","type":"resref","value":"abc"},"#,
                r#"{"label":"v","type":"void","value":"ab01"},"#,
                r#"{"label":"l","type":"cexolocstring","value":{"strref":-1,"substrings":[{"id":1,"text":"t"}]}},"#,
                r#"{"label":"o","type":"vector","value":["3f800000","00000000","80000000"]},"#,
                r#"{"label":"e","type":"list","value":[]}"#,
                r#"]}}"#
            )
        );
    }
}
