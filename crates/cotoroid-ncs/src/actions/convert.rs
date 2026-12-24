// SPDX-License-Identifier: GPL-3.0-or-later

//! Conversion routines: `IntToFloat`, `FloatToInt`, `IntToString`,
//! `FloatToString`, `StringToInt`, `StringToFloat`, `IntToHexString` and
//! `ObjectToString`.
//!
//! The behaviour is the C runtime's, which is what the original game most
//! likely used (xoreos formats floats with `printf("%*.*f")`), with the
//! decisions below for the cases C leaves open or the references disagree on.
//! Each one is pinned by a test in `tests/actions_convert.rs`.
//!
//! * **`FloatToString` / `PrintFloat` text** ([`format_float`]): `%*.*f`. The
//!   value is written in exact decimal expansion rounded half to even (the
//!   rounding of glibc and the UCRT), with `decimals` digits after the point;
//!   for `0` the point is kept with no digits after it (`5.`, C `%#.0f`;
//!   provisional, from content: all nine call sites in the game that ask for 0
//!   decimals, the swoop races' readout clip names, drop the last character of
//!   the text, so the original's has one after the digits); it is right-aligned with spaces in a field of at least
//!   `width` bytes. As in C, a negative `width` left-justifies in `|width|`
//!   bytes and a negative `decimals` means the default of 6. Negative zero and
//!   values that round to zero keep their sign (`-0.00`). `NaN` is `nan` (its
//!   sign and payload are not shown) and the infinities are `inf` and `-inf`,
//!   with no decimals. The documented ranges (0..=18 and 0..=9) are not
//!   enforced; only absurd values are capped so the text never exceeds
//!   [`MAX_TEXT_LEN`] bytes, the VM's string limit.
//! * **`FloatToInt`**: truncation toward zero (the C cast; both reone and
//!   KotOR.js truncate, although `nwscript.nss` says "nearest"). `NaN` gives 0
//!   and out-of-range values saturate (ADR-0006 decision 3), where the x87
//!   instruction would give `i32::MIN`.
//! * **`IntToFloat`**: the nearest `f32`, ties to even.
//! * **`StringToInt`**: `strtol` base 10: leading ASCII white space, an
//!   optional sign, then the digits; the first other byte ends the number.
//!   No digits give 0, there is no hexadecimal, and overflow saturates.
//! * **`StringToFloat`**: the decimal part of `strtod`: white space, sign,
//!   digits with an optional point, an optional exponent. `inf`, `nan` and
//!   hexadecimal text are not numbers (0.0), as with the CRT of the original
//!   era, so no non-finite value can enter a script from text. The prefix is
//!   rounded once, correctly, to `f32`; an overflow gives `+-f32::MAX`. The
//!   parse never depends on a locale.
//! * **`IntToHexString`**: `0x` and eight lower-case digits of the two's
//!   complement (the format `nwscript.nss` documents; xoreos agrees).
//! * **`ObjectToString`**: the object id in lower-case hexadecimal without
//!   padding (reone), so `OBJECT_INVALID` is `7f000000`.

use crate::binding::BindError;
use crate::nss::NssType;
use crate::vm::{ActionCall, DEFAULT_MAX_STRING_LEN, HostError, HostValue, ObjectId};

use super::{
    ActionBinder, ActionEnv, add, float_arg, int_arg, object_arg, string_arg, string_result,
};

/// The longest text [`format_float`] returns: the VM's default string limit.
pub const MAX_TEXT_LEN: usize = DEFAULT_MAX_STRING_LEN;

/// The most characters the number itself needs besides its decimals: a sign,
/// the 39 integer digits of `f32::MAX` and the point.
const NUMBER_OVERHEAD: usize = 48;

/// The precision of `%f` when none is given.
const DEFAULT_DECIMALS: usize = 6;

/// The text `FloatToString(value, width, decimals)` returns: `value` with
/// `decimals` digits after the point, aligned in at least `width` bytes (see
/// the module documentation for the exact rules). The result is never longer
/// than [`MAX_TEXT_LEN`] bytes.
#[must_use]
pub fn format_float(value: f32, width: i32, decimals: i32) -> Vec<u8> {
    let left_justify = width < 0;
    let width = usize::try_from(width.unsigned_abs())
        .unwrap_or(MAX_TEXT_LEN)
        .min(MAX_TEXT_LEN);
    let decimals = match usize::try_from(decimals) {
        Ok(d) => d.min(MAX_TEXT_LEN - NUMBER_OVERHEAD),
        Err(_) => DEFAULT_DECIMALS,
    };
    let body = if value.is_nan() {
        String::from("nan")
    } else if value.is_infinite() {
        String::from(if value < 0.0 { "-inf" } else { "inf" })
    } else if decimals == 0 {
        // The point stays with no decimals (C `%#.0f`): every script that asks
        // for 0 decimals strips the last character of the text.
        format!("{value:.0}.")
    } else {
        format!("{value:.decimals$}")
    };
    let pad = width.saturating_sub(body.len());
    let mut out = Vec::with_capacity(body.len() + pad);
    if left_justify {
        out.extend_from_slice(body.as_bytes());
        out.resize(out.len() + pad, b' ');
    } else {
        out.resize(pad, b' ');
        out.extend_from_slice(body.as_bytes());
    }
    out
}

/// The text `IntToString(value)` returns.
#[must_use]
pub fn int_to_string(value: i32) -> Vec<u8> {
    value.to_string().into_bytes()
}

/// The text `ObjectToString(object)` returns (and `PrintObject` prints).
#[must_use]
pub fn object_to_string(object: ObjectId) -> Vec<u8> {
    format!("{:x}", object.0).into_bytes()
}

/// The text `IntToHexString(value)` returns.
#[must_use]
pub fn int_to_hex_string(value: i32) -> Vec<u8> {
    format!("0x{:08x}", u32::from_ne_bytes(value.to_ne_bytes())).into_bytes()
}

/// `IntToFloat`: the nearest `f32`, ties to even.
#[must_use]
pub fn int_to_float(value: i32) -> f32 {
    value as f32
}

/// `FloatToInt`: truncation toward zero; `NaN` is 0 and out-of-range values
/// saturate.
#[must_use]
pub fn float_to_int(value: f32) -> i32 {
    if value.is_nan() {
        0
    } else if value >= 2_147_483_648.0 {
        i32::MAX
    } else if value <= -2_147_483_648.0 {
        i32::MIN
    } else {
        // In range, so the conversion only truncates.
        value as i32
    }
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | 0x09..=0x0d)
}

/// `StringToInt`: see the module documentation.
#[must_use]
pub fn string_to_int(text: &[u8]) -> i32 {
    let mut rest = text;
    while let [first, tail @ ..] = rest {
        if !is_space(*first) {
            break;
        }
        rest = tail;
    }
    let mut negative = false;
    if let [sign @ (b'+' | b'-'), tail @ ..] = rest {
        negative = *sign == b'-';
        rest = tail;
    }
    // The magnitude stops growing once it is past every i32.
    let mut magnitude: u64 = 0;
    for &b in rest {
        if !b.is_ascii_digit() {
            break;
        }
        magnitude = (magnitude * 10 + u64::from(b - b'0')).min(1 << 32);
    }
    // At most 2^32, so it fits an i64.
    let magnitude = i64::try_from(magnitude).unwrap_or(i64::MAX);
    if negative {
        i32::try_from(-magnitude).unwrap_or(i32::MIN)
    } else {
        i32::try_from(magnitude).unwrap_or(i32::MAX)
    }
}

/// `StringToFloat`: see the module documentation.
#[must_use]
pub fn string_to_float(text: &[u8]) -> f32 {
    let mut start = 0;
    while text.get(start).is_some_and(|b| is_space(*b)) {
        start += 1;
    }
    let mut end = start;
    if matches!(text.get(end), Some(b'+' | b'-')) {
        end += 1;
    }
    let digits = |from: usize| {
        text[from..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count()
    };
    let int_digits = digits(end);
    end += int_digits;
    let mut frac_digits = 0;
    if text.get(end) == Some(&b'.') {
        frac_digits = digits(end + 1);
        if int_digits + frac_digits > 0 {
            end += 1 + frac_digits;
        }
    }
    if int_digits + frac_digits == 0 {
        return 0.0;
    }
    if matches!(text.get(end), Some(b'e' | b'E')) {
        let mut exp = end + 1;
        if matches!(text.get(exp), Some(b'+' | b'-')) {
            exp += 1;
        }
        let exp_digits = digits(exp);
        if exp_digits > 0 {
            end = exp + exp_digits;
        }
    }
    // The prefix is ASCII by construction.
    let Ok(prefix) = std::str::from_utf8(&text[start..end]) else {
        return 0.0;
    };
    match prefix.parse::<f32>() {
        Ok(v) if v.is_infinite() => f32::MAX.copysign(v),
        Ok(v) => v,
        Err(_) => 0.0,
    }
}

fn int_to_float_h<S: ActionEnv>(_: &mut S, call: ActionCall<'_>) -> Result<HostValue, HostError> {
    Ok(HostValue::Float(int_to_float(int_arg(&call, 0)?)))
}

fn float_to_int_h<S: ActionEnv>(_: &mut S, call: ActionCall<'_>) -> Result<HostValue, HostError> {
    Ok(HostValue::Int(float_to_int(float_arg(&call, 0)?)))
}

fn int_to_string_h<S: ActionEnv>(_: &mut S, call: ActionCall<'_>) -> Result<HostValue, HostError> {
    Ok(string_result(int_to_string(int_arg(&call, 0)?)))
}

fn float_to_string_h<S: ActionEnv>(
    _: &mut S,
    call: ActionCall<'_>,
) -> Result<HostValue, HostError> {
    let text = format_float(float_arg(&call, 0)?, int_arg(&call, 1)?, int_arg(&call, 2)?);
    Ok(string_result(text))
}

fn string_to_int_h<S: ActionEnv>(_: &mut S, call: ActionCall<'_>) -> Result<HostValue, HostError> {
    Ok(HostValue::Int(string_to_int(
        string_arg(&call, 0)?.as_bytes(),
    )))
}

fn string_to_float_h<S: ActionEnv>(
    _: &mut S,
    call: ActionCall<'_>,
) -> Result<HostValue, HostError> {
    Ok(HostValue::Float(string_to_float(
        string_arg(&call, 0)?.as_bytes(),
    )))
}

fn int_to_hex_string_h<S: ActionEnv>(
    _: &mut S,
    call: ActionCall<'_>,
) -> Result<HostValue, HostError> {
    Ok(string_result(int_to_hex_string(int_arg(&call, 0)?)))
}

fn object_to_string_h<S: ActionEnv>(
    _: &mut S,
    call: ActionCall<'_>,
) -> Result<HostValue, HostError> {
    Ok(string_result(object_to_string(object_arg(&call, 0)?)))
}

pub(super) fn register<S: ActionEnv>(binder: &mut ActionBinder<S>) -> Result<(), BindError> {
    use NssType::{Float, Int, Object, String};
    add(binder, "IntToFloat", Float, &[Int], int_to_float_h::<S>)?;
    add(binder, "FloatToInt", Int, &[Float], float_to_int_h::<S>)?;
    add(binder, "IntToString", String, &[Int], int_to_string_h::<S>)?;
    add(
        binder,
        "FloatToString",
        String,
        &[Float, Int, Int],
        float_to_string_h::<S>,
    )?;
    add(binder, "StringToInt", Int, &[String], string_to_int_h::<S>)?;
    add(
        binder,
        "StringToFloat",
        Float,
        &[String],
        string_to_float_h::<S>,
    )?;
    add(
        binder,
        "IntToHexString",
        String,
        &[Int],
        int_to_hex_string_h::<S>,
    )?;
    add(
        binder,
        "ObjectToString",
        String,
        &[Object],
        object_to_string_h::<S>,
    )?;
    Ok(())
}
