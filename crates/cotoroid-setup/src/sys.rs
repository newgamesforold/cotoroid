// SPDX-License-Identifier: GPL-3.0-or-later
//! The Win32 calls: registry reads, disk space, fixed drives (all read only).
#![allow(unsafe_code)]

use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_EXPAND_SZ, REG_SZ, RegCloseKey,
    RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW,
};

use crate::registry::Hive;

/// `GetDriveTypeW` result for a fixed disk (`DRIVE_FIXED`, in a feature we do not enable).
const DRIVE_FIXED: u32 = 3;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn open(hive: Hive, key: &str) -> Option<HKEY> {
    let root = match hive {
        Hive::CurrentUser => HKEY_CURRENT_USER,
        Hive::LocalMachine => HKEY_LOCAL_MACHINE,
    };
    let name = wide(key);
    let mut handle: HKEY = null_mut();
    // SAFETY: `name` is NUL-terminated and outlives the call; `handle` is a
    // valid out pointer.
    let rc = unsafe { RegOpenKeyExW(root, name.as_ptr(), 0, KEY_READ, &mut handle) };
    (rc == ERROR_SUCCESS).then_some(handle)
}

pub(crate) fn reg_string(hive: Hive, key: &str, value: &str) -> Option<String> {
    let handle = open(hive, key)?;
    let name = wide(value);
    let mut kind = 0u32;
    let mut size = 0u32;
    // SAFETY: a size query with a null data pointer; all out pointers are valid.
    let rc = unsafe {
        RegQueryValueExW(
            handle,
            name.as_ptr(),
            null(),
            &mut kind,
            null_mut(),
            &mut size,
        )
    };
    let result = if rc == ERROR_SUCCESS
        && (kind == REG_SZ || kind == REG_EXPAND_SZ)
        && (1..=64 * 1024).contains(&size)
    {
        let mut buf = vec![0u16; (size as usize).div_ceil(2) + 1];
        let mut got = size;
        // SAFETY: `buf` holds at least `got` bytes.
        let rc = unsafe {
            RegQueryValueExW(
                handle,
                name.as_ptr(),
                null(),
                &mut kind,
                buf.as_mut_ptr().cast::<u8>(),
                &mut got,
            )
        };
        (rc == ERROR_SUCCESS).then(|| {
            let units = (got as usize / 2).min(buf.len());
            let text = String::from_utf16_lossy(&buf[..units]);
            text.trim_end_matches('\0').to_string()
        })
    } else {
        None
    };
    // SAFETY: `handle` was opened above and is closed once.
    unsafe { RegCloseKey(handle) };
    result
}

pub(crate) fn reg_subkeys(hive: Hive, key: &str) -> Vec<String> {
    let Some(handle) = open(hive, key) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for index in 0..4096u32 {
        let mut buf = [0u16; 256];
        let mut len = buf.len() as u32;
        // SAFETY: `buf` has `len` units; the optional pointers are null.
        let rc = unsafe {
            RegEnumKeyExW(
                handle,
                index,
                buf.as_mut_ptr(),
                &mut len,
                null(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        if rc != ERROR_SUCCESS {
            break;
        }
        out.push(String::from_utf16_lossy(
            &buf[..(len as usize).min(buf.len())],
        ));
    }
    // SAFETY: `handle` was opened above and is closed once.
    unsafe { RegCloseKey(handle) };
    out
}

pub(crate) fn fixed_drives() -> Vec<PathBuf> {
    // SAFETY: no arguments.
    let mask = unsafe { GetLogicalDrives() };
    (0..26u32)
        .filter(|i| mask & (1 << i) != 0)
        .filter_map(|i| {
            let letter = char::from(b'A' + u8::try_from(i).ok()?);
            let root = format!("{letter}:\\");
            let w = wide(&root);
            // SAFETY: `w` is NUL-terminated.
            let kind = unsafe { GetDriveTypeW(w.as_ptr()) };
            (kind == DRIVE_FIXED).then(|| PathBuf::from(root))
        })
        .collect()
}

pub(crate) fn free_space(path: &Path) -> Option<u64> {
    let w = wide(&path.to_string_lossy());
    let mut available = 0u64;
    // SAFETY: `w` is NUL-terminated; the other out pointers may be null.
    let ok = unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut available, null_mut(), null_mut()) };
    (ok != 0).then_some(available)
}
