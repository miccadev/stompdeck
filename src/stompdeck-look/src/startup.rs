// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — start-up failure message
// Copyright (C) 2026 Micca Dev
//
// Both programs need OpenGL 2.0 or newer to open a window. Release builds have no console, so
// when that fails the reason goes into a message box rather than the program just vanishing.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! The error shown when a program cannot open its window.

fn window_error_text(program: &str, details: &str) -> String {
    format!(
        "{program} could not open its window.\n\n\
         It draws with OpenGL 2.0 or newer, which this PC's graphics driver does not offer. \
         This happens in some virtual machines and remote sessions, or when Windows uses its basic \
         display driver. Installing the driver from the graphics card maker usually fixes it.\n\n\
         Details: {details}"
    )
}

/// Prints the error and, on Windows, shows it in a message box and waits until it is closed.
pub fn report_window_error(program: &str, details: &str) {
    report_error(program, &window_error_text(program, details));
}

/// Prints `text` and, on Windows, shows it in a message box titled `title` and waits until it is
/// closed. For a failure that happens before or without a window of its own.
pub fn report_error(title: &str, text: &str) {
    eprintln!("{text}");
    #[cfg(windows)]
    message_box(title, text);
}

#[cfg(windows)]
fn message_box(title: &str, text: &str) {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(hwnd: *mut core::ffi::c_void, text: *const u16, caption: *const u16, kind: u32)
        -> i32;
    }
    const MB_OK: u32 = 0x0;
    const MB_ICONERROR: u32 = 0x10;
    const MB_SETFOREGROUND: u32 = 0x1_0000;
    let (text, title) = (crate::win::wide(text), crate::win::wide(title));
    // SAFETY: both buffers are NUL-terminated UTF-16 and outlive the call. A null owner window is
    // allowed.
    unsafe {
        MessageBoxW(
            core::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_message_names_the_program_the_cause_and_the_details() {
        let t = super::window_error_text("Stompdeck Editor", "glutin error");
        assert!(t.starts_with("Stompdeck Editor could not open its window."));
        assert!(t.contains("OpenGL 2.0"));
        assert!(t.ends_with("Details: glutin error"));
    }
}
