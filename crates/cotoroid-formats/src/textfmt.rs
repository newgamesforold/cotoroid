// SPDX-License-Identifier: GPL-3.0-or-later

//! Line and token handling shared by the text formats ([`crate::lyt`],
//! [`crate::vis`]).
//!
//! Rules (see `specs/formats/lyt-vis.md`):
//!
//! * a leading UTF-8 byte-order mark is skipped and reported;
//! * a line ends at `\n`; one `\r` before it is dropped; a `\r` anywhere else
//!   is also a line break and is counted (reone eats the next character
//!   there; we do not);
//! * tokens are separated by one or more ASCII whitespace bytes (space, tab,
//!   `\x0b`, `\x0c`);
//! * input and line length are capped.

/// Largest input accepted.
pub(crate) const MAX_INPUT: usize = 4 << 20;
/// Longest line accepted, in bytes.
pub(crate) const MAX_LINE: usize = 4096;

/// One physical line.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Line<'a> {
    /// 1-based line number.
    pub(crate) number: usize,
    /// The bytes without the line break.
    pub(crate) bytes: &'a [u8],
}

/// Why splitting failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SplitError {
    /// Input longer than [`MAX_INPUT`].
    TooLarge(usize),
    /// A line longer than [`MAX_LINE`] (1-based line number).
    LineTooLong(usize),
}

/// The lines of an input plus what was noticed while splitting.
#[derive(Debug, Clone)]
pub(crate) struct Lines<'a> {
    pub(crate) lines: Vec<Line<'a>>,
    pub(crate) bom: bool,
    /// Line breaks that were a lone `\r`.
    pub(crate) lone_cr: usize,
    /// True if the last line had no line break.
    pub(crate) no_final_newline: bool,
}

pub(crate) fn split_lines(data: &[u8]) -> Result<Lines<'_>, SplitError> {
    if data.len() > MAX_INPUT {
        return Err(SplitError::TooLarge(data.len()));
    }
    let (data, bom) = match data.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        Some(rest) => (rest, true),
        None => (data, false),
    };
    let mut out = Lines {
        lines: Vec::new(),
        bom,
        lone_cr: 0,
        no_final_newline: false,
    };
    let mut start = 0usize;
    for (i, &b) in data.iter().enumerate() {
        let end = match b {
            b'\n' => {
                if i > start && data[i - 1] == b'\r' {
                    i - 1
                } else {
                    i
                }
            }
            b'\r' if data.get(i + 1) != Some(&b'\n') => {
                out.lone_cr += 1;
                i
            }
            _ => continue,
        };
        push_line(&mut out.lines, &data[start..end])?;
        start = i + 1;
    }
    if start < data.len() {
        out.no_final_newline = true;
        push_line(&mut out.lines, &data[start..])?;
    }
    Ok(out)
}

fn push_line<'a>(lines: &mut Vec<Line<'a>>, bytes: &'a [u8]) -> Result<(), SplitError> {
    let number = lines.len() + 1;
    if bytes.len() > MAX_LINE {
        return Err(SplitError::LineTooLong(number));
    }
    lines.push(Line { number, bytes });
    Ok(())
}

pub(crate) fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | 0x0B | 0x0C)
}

/// Split a line into tokens.
pub(crate) fn tokens(line: &[u8]) -> Vec<&[u8]> {
    line.split(|&b| is_space(b))
        .filter(|t| !t.is_empty())
        .collect()
}

/// True if the line has no token.
pub(crate) fn is_blank(line: &[u8]) -> bool {
    line.iter().all(|&b| is_space(b))
}

/// Parse a decimal unsigned integer (digits only, no sign).
pub(crate) fn parse_u32(token: &[u8]) -> Option<u32> {
    if token.is_empty() || !token.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(token).ok()?.parse().ok()
}

/// Parse a decimal float:
/// `[+-]? (digits ('.' digits?)? | '.' digits) ([eE][+-]?digits)?`.
/// Rejects `nan`, `inf`, hex and trailing garbage; the result must be finite.
pub(crate) fn parse_f32(token: &[u8]) -> Option<f32> {
    let mut i = 0;
    if matches!(token.first(), Some(b'+' | b'-')) {
        i = 1;
    }
    let int_start = i;
    while token.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    let int_digits = i - int_start;
    let mut frac_digits = 0;
    if token.get(i) == Some(&b'.') {
        i += 1;
        let f = i;
        while token.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        frac_digits = i - f;
    }
    if int_digits == 0 && frac_digits == 0 {
        return None;
    }
    if matches!(token.get(i), Some(b'e' | b'E')) {
        i += 1;
        if matches!(token.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        let e = i;
        while token.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        if i == e {
            return None;
        }
    }
    if i != token.len() {
        return None;
    }
    let value: f32 = std::str::from_utf8(token).ok()?.parse().ok()?;
    value.is_finite().then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(l: &Lines<'_>) -> Vec<String> {
        l.lines
            .iter()
            .map(|x| String::from_utf8_lossy(x.bytes).into_owned())
            .collect()
    }

    #[test]
    fn splits_lf_crlf_and_lone_cr() {
        let l = split_lines(b"a\r\nb\nc\rd").unwrap();
        assert_eq!(texts(&l), ["a", "b", "c", "d"]);
        assert_eq!(l.lone_cr, 1);
        assert!(l.no_final_newline);
        assert_eq!(l.lines[3].number, 4);
        let l = split_lines(b"\xEF\xBB\xBFx\n").unwrap();
        assert!(l.bom && !l.no_final_newline);
        assert_eq!(texts(&l), ["x"]);
        assert!(split_lines(b"").unwrap().lines.is_empty());
        assert_eq!(texts(&split_lines(b"\n\n").unwrap()), ["", ""]);
        // A CR at the very end is a lone CR (no LF follows).
        let l = split_lines(b"a\r").unwrap();
        assert_eq!(texts(&l), ["a"]);
        assert_eq!(l.lone_cr, 1);
    }

    #[test]
    fn caps_are_enforced() {
        assert_eq!(
            split_lines(&vec![b'a'; MAX_LINE + 1]).unwrap_err(),
            SplitError::LineTooLong(1)
        );
        assert!(split_lines(&vec![b'a'; MAX_LINE]).is_ok());
        assert!(matches!(
            split_lines(&vec![b'\n'; MAX_INPUT + 1]),
            Err(SplitError::TooLarge(_))
        ));
    }

    #[test]
    fn token_helpers() {
        assert_eq!(tokens(b"  a \t b  "), [&b"a"[..], &b"b"[..]]);
        assert!(is_blank(b" \t"));
        assert_eq!(parse_u32(b"12"), Some(12));
        assert_eq!(parse_u32(b"-1"), None);
        assert_eq!(parse_u32(b"+1"), None);
        assert_eq!(parse_u32(b"0x10"), None);
        assert_eq!(parse_u32(b"4294967296"), None);
        assert_eq!(parse_u32(b""), None);
    }

    #[test]
    fn float_grammar() {
        for (s, v) in [
            ("1", 1.0),
            ("-1.5", -1.5),
            ("+2.", 2.0),
            (".5", 0.5),
            ("1e3", 1000.0),
            ("1.5E-1", 0.15),
            ("0.000", 0.0),
        ] {
            assert_eq!(parse_f32(s.as_bytes()), Some(v), "{s}");
        }
        for s in [
            "", "-", ".", "e5", "1e", "1e+", "nan", "inf", "0x10", "1.5x", "1,5", "--1", "1e999",
        ] {
            assert_eq!(parse_f32(s.as_bytes()), None, "{s}");
        }
    }
}
