// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — small Windows helpers shared by the app and the installer
// Copyright (C) 2026 Micca Dev
//
// Windows calls that both programs need, declared by hand rather than through a Windows crate.
// They cover wide strings, known folders, the local clock and a few window functions.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Small Windows API helpers. Each `unsafe` function states what its caller must uphold.

use std::ffi::{OsStr, OsString, c_void};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::ptr::null_mut;

/// Windows `HANDLE`.
pub type Handle = *mut c_void;
/// Windows `HWND`.
pub type Hwnd = *mut c_void;
/// Callback for [`EnumWindows`]. Return zero to stop the enumeration.
pub type EnumProc = unsafe extern "system" fn(Hwnd, isize) -> i32;

/// A Windows `GUID` with its in-memory layout.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Guid {
    /// The first 8 hex digits.
    pub data1: u32,
    /// The next 4 hex digits.
    pub data2: u16,
    /// The next 4 hex digits.
    pub data3: u16,
    /// The last 16 hex digits, byte by byte.
    pub data4: [u8; 8],
}

impl Guid {
    /// Builds the GUID written `{data1-data2-data3-data4[0..2]-data4[2..8]}`.
    pub const fn new(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> Guid {
        Guid { data1, data2, data3, data4 }
    }
}

/// A date and time on the local wall clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    /// The full year, four digits.
    pub year: u16,
    /// 1 to 12.
    pub month: u8,
    /// 1 to 31.
    pub day: u8,
    /// 0 to 23.
    pub hour: u8,
    /// 0 to 59.
    pub minute: u8,
    /// 0 to 59.
    pub second: u8,
}

/// `SYSTEMTIME`, as `GetLocalTime` fills it.
#[repr(C)]
#[derive(Default)]
struct SystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn CloseHandle(handle: Handle) -> i32;
    fn GetLocalTime(time: *mut SystemTime);
}

#[link(name = "user32")]
unsafe extern "system" {
    /// Call `callback` for every top-level window, with `data`, until it returns zero.
    pub fn EnumWindows(callback: EnumProc, data: isize) -> i32;
    /// Returns the thread that created `window` and writes its process id to `pid`.
    pub fn GetWindowThreadProcessId(window: Hwnd, pid: *mut u32) -> u32;
    pub fn IsWindowVisible(window: Hwnd) -> i32;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoTaskMemFree(p: *mut c_void);
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHGetKnownFolderPath(id: *const Guid, flags: u32, token: Handle, path: *mut *mut u16) -> i32;
}

/// Encodes `s` as NUL-terminated UTF-16 for the wide Windows functions. Works for text and paths.
pub fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

/// Copies a string that Windows allocated with `CoTaskMemAlloc` into a path and frees it. Returns
/// `None` for a null pointer.
///
/// # Safety
/// `p` must be null or point to a NUL-terminated UTF-16 string from `CoTaskMemAlloc` that nothing
/// else frees or uses afterwards.
pub unsafe fn take_co_string(p: *mut u16) -> Option<PathBuf> {
    if p.is_null() {
        return None;
    }
    let mut n = 0;
    // SAFETY: the caller guarantees a NUL terminator, and the loop stops there.
    while unsafe { *p.add(n) } != 0 {
        n += 1;
    }
    // SAFETY: `n` units were just read from `p`, so the slice is in bounds.
    let s = OsString::from_wide(unsafe { std::slice::from_raw_parts(p, n) });
    // SAFETY: the caller guarantees a `CoTaskMemAlloc` block, and this is the only place it is freed.
    unsafe { CoTaskMemFree(p.cast()) };
    Some(PathBuf::from(s))
}

/// Looks up a known folder such as `FOLDERID_Documents` for the current user. Returns `None` if
/// Windows has no such folder.
pub fn known_folder(id: &Guid) -> Option<PathBuf> {
    let mut p = null_mut();
    // SAFETY: `id` and `p` are valid pointers. Windows stores an allocation in `p` even when the
    // call fails, and it is freed below.
    let hr = unsafe { SHGetKnownFolderPath(id, 0, null_mut(), &mut p) };
    // SAFETY: `p` is null or the string Windows allocated just now, freed only here.
    let path = unsafe { take_co_string(p) };
    path.filter(|_| hr >= 0)
}

/// The current local date and time.
pub fn local_time() -> LocalTime {
    let mut t = SystemTime::default();
    // SAFETY: `t` is a valid SYSTEMTIME that Windows fills.
    unsafe { GetLocalTime(&mut t) };
    // Every field except the year fits in a byte.
    let small = |v: u16| v as u8;
    LocalTime {
        year: t.year,
        month: small(t.month),
        day: small(t.day),
        hour: small(t.hour),
        minute: small(t.minute),
        second: small(t.second),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_strings_end_with_one_nul() {
        assert_eq!(wide("ab"), vec![u16::from(b'a'), u16::from(b'b'), 0]);
        assert_eq!(wide(""), vec![0]);
        assert_eq!(wide(std::path::Path::new("é")), vec![0xE9, 0]);
    }

    #[test]
    fn the_windows_folder_is_known_and_the_clock_reads() {
        const FOLDERID_WINDOWS: Guid =
            Guid::new(0xF38B_F404, 0x1D43, 0x42F2, [0x93, 0x05, 0x67, 0xDE, 0x0B, 0x28, 0xFC, 0x23]);
        assert!(known_folder(&FOLDERID_WINDOWS).is_some_and(|p| p.is_dir()));
        let now = local_time();
        assert!(now.year >= 2024 && (1..=12).contains(&now.month) && (1..=31).contains(&now.day));
    }
}
