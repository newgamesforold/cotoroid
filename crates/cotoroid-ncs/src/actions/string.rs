// SPDX-License-Identifier: GPL-3.0-or-later

//! String routines: `GetStringLength`, `GetStringUpperCase`,
//! `GetStringLowerCase`, `GetStringRight`, `GetStringLeft`, `InsertString`,
//! `GetSubString` and `FindSubString`.
//!
//! Script strings are byte strings in the game's single-byte code page. Every
//! position and count is a **byte** offset, nothing is decoded as UTF-8, and
//! embedded NULs are ordinary bytes. Decisions (xoreos is the only reference
//! that implements all of them for KotOR; reone and KotOR.js are partial or
//! follow JavaScript semantics), each pinned by `tests/actions_string.rs`:
//!
//! * **Case mapping** is ASCII only; bytes of 0x80 and above are unchanged
//!   (the "C" locale).
//! * **Errors give the empty string**, as `nwscript.nss` documents. A count
//!   that is negative, or larger than the string, is an error for
//!   `GetStringLeft` and `GetStringRight` (xoreos and reone agree; KotOR.js
//!   would return the whole string); a count equal to the length returns the
//!   whole string.
//! * **`GetSubString`** returns the empty string for a negative start, a
//!   start at or past the end, or a count of 0 or less (xoreos); a count that
//!   runs past the end is cut at the end. KotOR.js counts a negative start
//!   from the end instead; that is not followed.
//! * **`InsertString`** returns the empty string for a negative position
//!   (xoreos) and appends for a position past the end (xoreos and KotOR.js).
//!   A result longer than the VM's string limit is a [`HostError`] (which
//!   aborts the script), as the VM itself rejects longer strings.
//! * **`FindSubString`** returns the byte index of the first occurrence, or -1;
//!   the empty needle is found at 0 (reone, KotOR.js and C `strstr` agree).
//!   The search is linear in both lengths.

use crate::binding::BindError;
use crate::nss::NssType;
use crate::vm::{ActionCall, DEFAULT_MAX_STRING_LEN, HostError, HostValue};

use super::{ActionBinder, ActionEnv, add, failed, int_arg, string_arg, string_result};

/// The longest string `InsertString` produces: the VM's default string limit.
pub const MAX_STRING_LEN: usize = DEFAULT_MAX_STRING_LEN;

/// `GetStringLeft`: the first `count` bytes, or empty on error.
#[must_use]
pub fn left(s: &[u8], count: i32) -> &[u8] {
    match usize::try_from(count) {
        Ok(n) if n <= s.len() => &s[..n],
        _ => &[],
    }
}

/// `GetStringRight`: the last `count` bytes, or empty on error.
#[must_use]
pub fn right(s: &[u8], count: i32) -> &[u8] {
    match usize::try_from(count) {
        Ok(n) if n <= s.len() => &s[s.len() - n..],
        _ => &[],
    }
}

/// `GetSubString`: up to `count` bytes from `start`, or empty on error.
#[must_use]
pub fn sub_string(s: &[u8], start: i32, count: i32) -> &[u8] {
    let (Ok(start), Ok(count)) = (usize::try_from(start), usize::try_from(count)) else {
        return &[];
    };
    if start >= s.len() || count == 0 {
        return &[];
    }
    let end = start.saturating_add(count).min(s.len());
    &s[start..end]
}

/// `FindSubString`: the index of the first occurrence of `needle`.
#[must_use]
pub fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    if needle.len() > hay.len() {
        return None;
    }
    // Knuth-Morris-Pratt, so the cost is linear whatever the contents.
    let mut fail = vec![0usize; needle.len()];
    let mut k = 0;
    for (i, &b) in needle.iter().enumerate().skip(1) {
        while k > 0 && b != needle[k] {
            k = fail[k - 1];
        }
        if b == needle[k] {
            k += 1;
        }
        fail[i] = k;
    }
    k = 0;
    for (i, &b) in hay.iter().enumerate() {
        while k > 0 && b != needle[k] {
            k = fail[k - 1];
        }
        if b == needle[k] {
            k += 1;
        }
        if k == needle.len() {
            return Some(i + 1 - k);
        }
    }
    None
}

fn length_h<S: ActionEnv>(_: &mut S, call: ActionCall<'_>) -> Result<HostValue, HostError> {
    let len = string_arg(&call, 0)?.len();
    Ok(HostValue::Int(i32::try_from(len).unwrap_or(i32::MAX)))
}

fn upper_h<S: ActionEnv>(_: &mut S, call: ActionCall<'_>) -> Result<HostValue, HostError> {
    Ok(string_result(
        string_arg(&call, 0)?.as_bytes().to_ascii_uppercase(),
    ))
}

fn lower_h<S: ActionEnv>(_: &mut S, call: ActionCall<'_>) -> Result<HostValue, HostError> {
    Ok(string_result(
        string_arg(&call, 0)?.as_bytes().to_ascii_lowercase(),
    ))
}

fn right_h<S: ActionEnv>(_: &mut S, call: ActionCall<'_>) -> Result<HostValue, HostError> {
    let s = string_arg(&call, 0)?;
    let n = int_arg(&call, 1)?;
    Ok(string_result(right(s.as_bytes(), n).to_vec()))
}

fn left_h<S: ActionEnv>(_: &mut S, call: ActionCall<'_>) -> Result<HostValue, HostError> {
    let s = string_arg(&call, 0)?;
    let n = int_arg(&call, 1)?;
    Ok(string_result(left(s.as_bytes(), n).to_vec()))
}

fn insert_h<S: ActionEnv>(_: &mut S, call: ActionCall<'_>) -> Result<HostValue, HostError> {
    let dest = string_arg(&call, 0)?.as_bytes();
    let ins = string_arg(&call, 1)?.as_bytes();
    let Ok(pos) = usize::try_from(int_arg(&call, 2)?) else {
        return Ok(string_result(Vec::new()));
    };
    let pos = pos.min(dest.len());
    let total = dest.len().saturating_add(ins.len());
    if total > MAX_STRING_LEN {
        return Err(failed(
            &call,
            format!("InsertString result of {total} bytes is over the limit of {MAX_STRING_LEN}"),
        ));
    }
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&dest[..pos]);
    out.extend_from_slice(ins);
    out.extend_from_slice(&dest[pos..]);
    Ok(string_result(out))
}

fn sub_h<S: ActionEnv>(_: &mut S, call: ActionCall<'_>) -> Result<HostValue, HostError> {
    let s = string_arg(&call, 0)?;
    let start = int_arg(&call, 1)?;
    let count = int_arg(&call, 2)?;
    Ok(string_result(
        sub_string(s.as_bytes(), start, count).to_vec(),
    ))
}

fn find_h<S: ActionEnv>(_: &mut S, call: ActionCall<'_>) -> Result<HostValue, HostError> {
    let hay = string_arg(&call, 0)?;
    let needle = string_arg(&call, 1)?;
    let at = find(hay.as_bytes(), needle.as_bytes())
        .map_or(-1, |i| i32::try_from(i).unwrap_or(i32::MAX));
    Ok(HostValue::Int(at))
}

pub(super) fn register<S: ActionEnv>(binder: &mut ActionBinder<S>) -> Result<(), BindError> {
    use NssType::{Int, String};
    add(binder, "GetStringLength", Int, &[String], length_h::<S>)?;
    add(
        binder,
        "GetStringUpperCase",
        String,
        &[String],
        upper_h::<S>,
    )?;
    add(
        binder,
        "GetStringLowerCase",
        String,
        &[String],
        lower_h::<S>,
    )?;
    add(
        binder,
        "GetStringRight",
        String,
        &[String, Int],
        right_h::<S>,
    )?;
    add(binder, "GetStringLeft", String, &[String, Int], left_h::<S>)?;
    add(
        binder,
        "InsertString",
        String,
        &[String, String, Int],
        insert_h::<S>,
    )?;
    add(
        binder,
        "GetSubString",
        String,
        &[String, Int, Int],
        sub_h::<S>,
    )?;
    add(binder, "FindSubString", Int, &[String, String], find_h::<S>)?;
    Ok(())
}
