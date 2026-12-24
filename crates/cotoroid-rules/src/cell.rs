// SPDX-License-Identifier: GPL-3.0-or-later

//! Cell parsing: integers (decimal or `0x` hex) and decimal fractions turned
//! into integer thousandths without ever touching a float (ADR-0006).

/// Parses an integer cell: optional sign, then decimal digits or `0x`/`0X` and
/// hex digits. Surrounding ASCII whitespace is ignored. `None` for anything
/// else, including overflow of `i64`.
#[must_use]
pub fn parse_int(text: &str) -> Option<i64> {
    let text = text.trim_ascii();
    let (negative, rest) = match text.as_bytes().first()? {
        b'-' => (true, &text[1..]),
        b'+' => (false, &text[1..]),
        _ => (false, text),
    };
    let magnitude: i128 =
        if let Some(hex) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
            if hex.is_empty() || hex.len() > 16 {
                return None;
            }
            i128::from(u64::from_str_radix(hex, 16).ok()?)
        } else {
            if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            // At most 19 digits keeps the parse inside u64; longer is out of range anyway.
            if rest.len() > 19 {
                return None;
            }
            i128::from(rest.parse::<u64>().ok()?)
        };
    let value = if negative { -magnitude } else { magnitude };
    i64::try_from(value).ok()
}

/// Parses a decimal fraction such as `1.5`, `-0.25`, `3` or `.5` into integer
/// **thousandths**, rounding the exact decimal value to the nearest thousandth
/// with ties to even (the rule ADR-0006 uses for coordinates). No exponent, no
/// `inf`/`nan`. `None` for anything else or when the result does not fit `i32`.
///
/// The conversion is done on the digit string, so it is exact and identical on
/// every platform; it differs from `quantise_mm(f32)` only for decimals that
/// are not exactly representable as `f32`, and then by at most one thousandth.
#[must_use]
pub fn parse_milli(text: &str) -> Option<i32> {
    let text = text.trim_ascii();
    let (negative, rest) = match text.as_bytes().first()? {
        b'-' => (true, &text[1..]),
        b'+' => (false, &text[1..]),
        _ => (false, text),
    };
    let (int_part, frac_part) = match rest.split_once('.') {
        Some((i, f)) => (i, f),
        None => (rest, ""),
    };
    if int_part.is_empty() && frac_part.is_empty() {
        return None;
    }
    if !int_part.bytes().all(|b| b.is_ascii_digit())
        || !frac_part.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    // Reject absurd magnitudes before any arithmetic.
    let int_trimmed = int_part.trim_start_matches('0');
    if int_trimmed.len() > 12 {
        return None;
    }
    let int_value: i64 = if int_trimmed.is_empty() {
        0
    } else {
        int_trimmed.parse().ok()?
    };
    let frac = frac_part.as_bytes();
    let digit = |i: usize| i64::from(frac.get(i).map_or(0, |b| b - b'0'));
    let mut thousandths = int_value * 1000 + digit(0) * 100 + digit(1) * 10 + digit(2);
    // Round on the remaining digits: more than half rounds up, exactly half to even.
    let rest_digits = frac.get(3..).unwrap_or(&[]);
    let first = rest_digits.first().map_or(0, |b| b - b'0');
    let tail_nonzero = rest_digits.iter().skip(1).any(|b| *b != b'0');
    let round_up = match first.cmp(&5) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => tail_nonzero || thousandths % 2 == 1,
    };
    if round_up {
        thousandths += 1;
    }
    let signed = if negative { -thousandths } else { thousandths };
    i32::try_from(signed).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integers() {
        assert_eq!(parse_int("0"), Some(0));
        assert_eq!(parse_int("  42 "), Some(42));
        assert_eq!(parse_int("-7"), Some(-7));
        assert_eq!(parse_int("+7"), Some(7));
        assert_eq!(parse_int("0x1F"), Some(31));
        assert_eq!(parse_int("0X00"), Some(0));
        assert_eq!(parse_int("-0x10"), Some(-16));
        assert_eq!(parse_int("0x7FFFFFFF"), Some(0x7FFF_FFFF));
        assert_eq!(parse_int("0xFFFFFFFF"), Some(0xFFFF_FFFF));
        for bad in [
            "",
            " ",
            "-",
            "0x",
            "1.5",
            "abc",
            "1 2",
            "0xZZ",
            "99999999999999999999999",
            "--1",
        ] {
            assert_eq!(parse_int(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn milli_exact_values() {
        assert_eq!(parse_milli("0"), Some(0));
        assert_eq!(parse_milli("1.5"), Some(1500));
        assert_eq!(parse_milli("-1.5"), Some(-1500));
        assert_eq!(parse_milli("12"), Some(12_000));
        assert_eq!(parse_milli(".5"), Some(500));
        assert_eq!(parse_milli("5."), Some(5000));
        assert_eq!(parse_milli("0.001"), Some(1));
        assert_eq!(parse_milli("0.125"), Some(125));
    }

    #[test]
    fn milli_rounds_ties_to_even() {
        assert_eq!(parse_milli("0.0005"), Some(0));
        assert_eq!(parse_milli("0.0015"), Some(2));
        assert_eq!(parse_milli("0.0025"), Some(2));
        assert_eq!(parse_milli("-0.0005"), Some(0));
        assert_eq!(parse_milli("-0.0015"), Some(-2));
        assert_eq!(parse_milli("0.00051"), Some(1));
        assert_eq!(parse_milli("0.00049"), Some(0));
        assert_eq!(parse_milli("1.2345"), Some(1234));
        assert_eq!(parse_milli("1.2355"), Some(1236));
        assert_eq!(parse_milli("1.23551"), Some(1236));
    }

    #[test]
    fn milli_rejects_junk() {
        for bad in [
            "",
            ".",
            "-",
            "1e3",
            "nan",
            "inf",
            "1.2.3",
            "1,5",
            "0x10",
            "9999999999999",
        ] {
            assert_eq!(parse_milli(bad), None, "{bad:?}");
        }
        // i32 overflow.
        assert_eq!(parse_milli("2147483.648"), None);
        assert_eq!(parse_milli("2147483.647"), Some(i32::MAX));
        assert_eq!(parse_milli("-2147483.648"), Some(i32::MIN));
    }
}
