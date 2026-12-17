// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — Windows calls of the installer
// Copyright (C) 2026 Micca Dev
//
// The few Windows functions the installer needs, called directly rather than through a Windows
// crate. The registry lives in `registry`, the COM objects in `com`, and rights and processes in
// `process`.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! The installer never goes online itself. The only link it opens is the repository page, which
//! it hands to the default browser when the user asks for it.

use std::ffi::c_void;
use std::io;
use std::path::Path;
use std::ptr::{null, null_mut};

use stompdeck_look::win::{Guid, Handle, known_folder, local_time, wide};

use crate::paths::KnownDirs;

mod com;
mod process;
mod registry;

pub use com::{ShellLinks, com_init, pick_folder};
pub use process::{Elevated, close_app, delete_after_exit, is_elevated, is_running, run_elevated};
pub use registry::WinRegistry;

const fn guid(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> Guid {
    Guid::new(data1, data2, data3, data4)
}

// Known folders.
const FOLDERID_LOCAL_APP_DATA: Guid =
    guid(0xF1B3_2785, 0x6FBA, 0x4FCF, [0x9D, 0x55, 0x7B, 0x8E, 0x7F, 0x15, 0x70, 0x91]);
const FOLDERID_PROGRAM_FILES: Guid =
    guid(0x905E_63B6, 0xC1BF, 0x494E, [0xB2, 0x9C, 0x65, 0xB7, 0x32, 0xD3, 0xD2, 0x1A]);
const FOLDERID_PROGRAMS: Guid =
    guid(0xA77F_5D77, 0x2E2B, 0x44C3, [0xA6, 0xA2, 0xAB, 0xA6, 0x01, 0x05, 0x4A, 0x51]);
const FOLDERID_COMMON_PROGRAMS: Guid =
    guid(0x0139_D44E, 0x6AFE, 0x49F2, [0x86, 0x90, 0x3D, 0xAF, 0xCA, 0xE6, 0xFF, 0xB8]);
const FOLDERID_DESKTOP: Guid =
    guid(0xB4BF_CC3A, 0xDB2C, 0x424C, [0xB0, 0x29, 0x7F, 0xE9, 0x9A, 0x87, 0xC6, 0x41]);
const FOLDERID_PUBLIC_DESKTOP: Guid =
    guid(0xC4AA_340D, 0xF20F, 0x4863, [0xAF, 0xEF, 0xF8, 0x7E, 0xF2, 0xE6, 0xBA, 0x25]);
const FOLDERID_WINDOWS: Guid =
    guid(0xF38B_F404, 0x1D43, 0x42F2, [0x93, 0x05, 0x67, 0xDE, 0x0B, 0x28, 0xFC, 0x23]);
const SW_SHOWNORMAL: i32 = 1;

#[repr(C)]
struct OsVersionInfoW {
    size: u32,
    major: u32,
    minor: u32,
    build: u32,
    platform: u32,
    service_pack: [u16; 128],
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteW(
        hwnd: Handle,
        verb: *const u16,
        file: *const u16,
        params: *const u16,
        dir: *const u16,
        show: i32,
    ) -> isize;
    fn SHChangeNotify(event: i32, flags: u32, item1: *const c_void, item2: *const c_void);
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn RtlGetVersion(info: *mut OsVersionInfoW) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetDiskFreeSpaceExW(
        dir: *const u16,
        free_to_caller: *mut u64,
        total: *mut u64,
        total_free: *mut u64,
    ) -> i32;
}

/// The folders of this computer and user.
pub fn known_dirs() -> io::Result<KnownDirs> {
    let folder = |id: &Guid| {
        known_folder(id).ok_or_else(|| io::Error::other("Windows could not find one of its standard folders"))
    };
    Ok(KnownDirs {
        local_app_data: folder(&FOLDERID_LOCAL_APP_DATA)?,
        program_files: folder(&FOLDERID_PROGRAM_FILES)?,
        user_programs: folder(&FOLDERID_PROGRAMS)?,
        common_programs: folder(&FOLDERID_COMMON_PROGRAMS)?,
        user_desktop: folder(&FOLDERID_DESKTOP)?,
        common_desktop: folder(&FOLDERID_PUBLIC_DESKTOP)?,
        windows: folder(&FOLDERID_WINDOWS)?,
    })
}

/// Free space for this user on the drive of `dir`, measured at the nearest folder that exists.
pub fn free_bytes(dir: &Path) -> Option<u64> {
    let existing = dir.ancestors().find(|p| p.is_dir())?;
    let mut free = 0u64;
    // SAFETY: the path is NUL-terminated. Windows writes only the counts it gets pointers for, and
    // the others are null.
    let ok = unsafe { GetDiskFreeSpaceExW(wide(existing).as_ptr(), &mut free, null_mut(), null_mut()) };
    (ok != 0).then_some(free)
}

/// The real Windows version, whatever the program's manifest says, or `None` if it cannot be
/// read.
pub fn windows_version() -> Option<crate::winver::WindowsVersion> {
    // SAFETY: all zeros is a valid OSVERSIONINFOW.
    let mut info: OsVersionInfoW = unsafe { std::mem::zeroed() };
    info.size = std::mem::size_of::<OsVersionInfoW>() as u32;
    // SAFETY: `info` is zeroed and its size is set, as the API requires. Windows fills the rest.
    let status = unsafe { RtlGetVersion(&mut info) };
    (status == 0).then_some(crate::winver::WindowsVersion {
        major: info.major,
        minor: info.minor,
        build: info.build,
    })
}

/// Tells Explorer that file types changed, so new icons and open commands take effect at once.
pub fn file_types_changed() {
    const SHCNE_ASSOCCHANGED: i32 = 0x0800_0000;
    const SHCNF_IDLIST: u32 = 0;
    // SAFETY: this event takes no items, so both may be null.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, null(), null()) };
}

/// Today's local date as `YYYYMMDD`, for the uninstall entry.
pub fn today() -> String {
    let t = local_time();
    format!("{:04}{:02}{:02}", t.year, t.month, t.day)
}

/// Opens `url` in the default browser.
pub fn open_url(url: &str) {
    // SAFETY: the strings are NUL-terminated and live across the call.
    unsafe {
        ShellExecuteW(null_mut(), wide("open").as_ptr(), wide(url).as_ptr(), null(), null(), SW_SHOWNORMAL);
    }
}
