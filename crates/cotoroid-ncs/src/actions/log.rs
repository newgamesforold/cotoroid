// SPDX-License-Identifier: GPL-3.0-or-later

//! The logging routines: `PrintString`, `PrintInteger`, `PrintFloat`,
//! `PrintObject`, `PrintVector` and `WriteTimestampedLogEntry`.
//!
//! Each call hands exactly one [`LogEntry`] to the host's sink
//! ([`ActionEnv::write_log`]) and returns `void`. The library never writes to
//! stdout, stderr or a file, and never reads a clock: the host decides what a
//! [`LogKind::Print`] entry becomes (the original wrote them to the game's
//! log file) and stamps a [`LogKind::Timestamped`] entry from its own time.
//!
//! # Text
//!
//! Entries carry raw script bytes. The formats are the ones the prototype
//! comments describe; where they do not say, the choice below is Cotoroid's
//! (these are debugging lines, not gameplay):
//!
//! * `PrintString(s)`: `s` unchanged.
//! * `PrintInteger(n)`: decimal ([`convert::int_to_string`]).
//! * `PrintFloat(f, width, decimals)`: [`convert::format_float`] with the
//!   arguments as given (the prototype defaults are 18 and 9).
//! * `PrintObject(o)`: [`convert::object_to_string`] (the object's id).
//! * `PrintVector(v, prepend)`: `x=<x> y=<y> z=<z>` with each component
//!   formatted by `format_float(c, 0, 6)`, preceded by `PRINTVECTOR:` and a
//!   space when `prepend` is non-zero (the prototype comment: "if this is TRUE,
//!   the message will be prefixed with `PRINTVECTOR:`"; the layout follows
//!   KotOR.js).
//! * `WriteTimestampedLogEntry(s)`: `s` unchanged, as a
//!   [`LogKind::Timestamped`] entry.
//!
//! # Size
//!
//! An entry is at most [`MAX_LOG_ENTRY_BYTES`] bytes: a longer string is cut
//! at that length (at a byte, not a character; the code page is single-byte).
//! A script can build strings up to the VM's limit of 65,536 bytes, and a
//! tight loop of such prints must not be able to make the sink allocate
//! gigabytes; the host's sink should bound the number of entries as well
//! ([`SimpleEnv`](super::SimpleEnv) keeps 4,096).

use crate::binding::BindError;
use crate::nss::NssType;
use crate::vm::{ActionCall, HostError, HostValue, ScriptString};

use super::{
    ActionBinder, ActionEnv, LogEntry, LogKind, add, convert, float_arg, int_arg, object_arg,
    string_arg, vector_arg,
};

/// The longest text of one log entry, in bytes; longer text is truncated.
pub const MAX_LOG_ENTRY_BYTES: usize = 4096;

/// The prefix `PrintVector` adds when `bPrepend` is true.
pub const PRINT_VECTOR_PREFIX: &[u8] = b"PRINTVECTOR:";

/// Build an entry, truncating `text` to [`MAX_LOG_ENTRY_BYTES`].
fn entry(kind: LogKind, mut text: Vec<u8>) -> LogEntry {
    text.truncate(MAX_LOG_ENTRY_BYTES);
    LogEntry {
        kind,
        text: ScriptString::from(text),
    }
}

/// The text `PrintVector(v, prepend)` logs.
#[must_use]
pub fn format_vector(v: crate::vm::Vector, prepend: bool) -> Vec<u8> {
    let mut out = Vec::new();
    if prepend {
        out.extend_from_slice(PRINT_VECTOR_PREFIX);
        out.push(b' ');
    }
    for (label, value) in [(b'x', v.x), (b'y', v.y), (b'z', v.z)] {
        if label != b'x' {
            out.push(b' ');
        }
        out.push(label);
        out.push(b'=');
        out.extend_from_slice(&convert::format_float(value, 0, 6));
    }
    out
}

fn print_string_h<S: ActionEnv>(env: &mut S, call: ActionCall<'_>) -> Result<HostValue, HostError> {
    let text = string_arg(&call, 0)?.as_bytes().to_vec();
    env.write_log(entry(LogKind::Print, text));
    Ok(HostValue::Void)
}

fn print_integer_h<S: ActionEnv>(
    env: &mut S,
    call: ActionCall<'_>,
) -> Result<HostValue, HostError> {
    let text = convert::int_to_string(int_arg(&call, 0)?);
    env.write_log(entry(LogKind::Print, text));
    Ok(HostValue::Void)
}

fn print_float_h<S: ActionEnv>(env: &mut S, call: ActionCall<'_>) -> Result<HostValue, HostError> {
    let text = convert::format_float(float_arg(&call, 0)?, int_arg(&call, 1)?, int_arg(&call, 2)?);
    env.write_log(entry(LogKind::Print, text));
    Ok(HostValue::Void)
}

fn print_object_h<S: ActionEnv>(env: &mut S, call: ActionCall<'_>) -> Result<HostValue, HostError> {
    let text = convert::object_to_string(object_arg(&call, 0)?);
    env.write_log(entry(LogKind::Print, text));
    Ok(HostValue::Void)
}

fn print_vector_h<S: ActionEnv>(env: &mut S, call: ActionCall<'_>) -> Result<HostValue, HostError> {
    let text = format_vector(vector_arg(&call, 0)?, int_arg(&call, 1)? != 0);
    env.write_log(entry(LogKind::Print, text));
    Ok(HostValue::Void)
}

fn timestamped_h<S: ActionEnv>(env: &mut S, call: ActionCall<'_>) -> Result<HostValue, HostError> {
    let text = string_arg(&call, 0)?.as_bytes().to_vec();
    env.write_log(entry(LogKind::Timestamped, text));
    Ok(HostValue::Void)
}

pub(super) fn register<S: ActionEnv>(binder: &mut ActionBinder<S>) -> Result<(), BindError> {
    use NssType::{Float, Int, Object, String as Str, Vector as Vec3, Void};
    add(binder, "PrintString", Void, &[Str], print_string_h::<S>)?;
    add(binder, "PrintInteger", Void, &[Int], print_integer_h::<S>)?;
    add(
        binder,
        "PrintFloat",
        Void,
        &[Float, Int, Int],
        print_float_h::<S>,
    )?;
    add(binder, "PrintObject", Void, &[Object], print_object_h::<S>)?;
    add(
        binder,
        "PrintVector",
        Void,
        &[Vec3, Int],
        print_vector_h::<S>,
    )?;
    add(
        binder,
        "WriteTimestampedLogEntry",
        Void,
        &[Str],
        timestamped_h::<S>,
    )?;
    Ok(())
}
