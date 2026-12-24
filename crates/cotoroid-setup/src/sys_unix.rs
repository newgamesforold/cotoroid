// SPDX-License-Identifier: GPL-3.0-or-later
//! Unix disk-space lookup via `statvfs`.

#![allow(unsafe_code)]

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// Free bytes available to unprivileged callers on the filesystem holding `path`.
#[allow(clippy::useless_conversion)]
pub(crate) fn free_space(path: &Path) -> Option<u64> {
    let c_path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::zeroed();
    // SAFETY: `c_path` is a valid NUL-terminated path and `stat` points to
    // writable `libc::statvfs` storage.
    let rc = unsafe { libc::statvfs(c_path.as_ptr(), stat.as_mut_ptr()) };
    if rc != 0 {
        return None;
    }
    // SAFETY: `statvfs` returned 0, so `stat` is fully initialised.
    let stat = unsafe { stat.assume_init() };
    let block_size = u64::from(if stat.f_frsize > 0 {
        stat.f_frsize
    } else {
        stat.f_bsize
    });
    u64::try_from(stat.f_bavail)
        .ok()
        .map(|blocks| blocks.saturating_mul(block_size))
}
