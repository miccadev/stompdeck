// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — small Windows helpers
// Copyright (C) 2026 Micca Dev
//
// Windows helpers that several parts of the app share, such as wide strings, the known folder ids
// and a plain message box.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::ffi::c_void;

pub use stompdeck_look::win::{Guid, known_folder, wide};

/// Windows' SYSTEMTIME, a calendar date and time.
#[repr(C)]
#[derive(Default)]
pub struct SystemTime {
    pub year: u16,
    /// Starts at 1 for January.
    pub month: u16,
    /// Starts at 0 for Sunday.
    pub day_of_week: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
    pub milliseconds: u16,
}

/// FOLDERID_Desktop.
pub const DESKTOP: Guid =
    Guid::new(0xB4BF_CC3A, 0xDB2C, 0x424C, [0xB0, 0x29, 0x7F, 0xE9, 0x9A, 0x87, 0xC6, 0x41]);
/// FOLDERID_Documents.
pub const DOCUMENTS: Guid =
    Guid::new(0xFDD3_9AD0, 0x238F, 0x46AF, [0xAD, 0xB4, 0x6C, 0x85, 0x48, 0x03, 0x69, 0xC7]);
/// FOLDERID_Downloads.
pub const DOWNLOADS: Guid =
    Guid::new(0x374D_E290, 0x123F, 0x4565, [0x91, 0x64, 0x39, 0xC4, 0x92, 0x5E, 0x46, 0x7B]);
/// FOLDERID_Music.
pub const MUSIC: Guid =
    Guid::new(0x4BD8_D571, 0x6D19, 0x48D3, [0xBE, 0x97, 0x42, 0x22, 0x20, 0x08, 0x0E, 0x43]);

#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBoxW(hwnd: *mut c_void, text: *const u16, caption: *const u16, kind: u32) -> i32;
}

/// Shows a warning box with an OK button in front of other windows and waits until the user
/// closes it.
pub fn message_box(title: &str, text: &str) {
    const MB_OK: u32 = 0x0;
    const MB_ICONWARNING: u32 = 0x30;
    const MB_SETFOREGROUND: u32 = 0x1_0000;
    let (text, title) = (wide(text), wide(title));
    // SAFETY: both buffers are NUL-terminated UTF-16 and outlive the call. A null owner window is
    // allowed.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONWARNING | MB_SETFOREGROUND,
        )
    };
}
