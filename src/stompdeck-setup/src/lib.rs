// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — installer library
// Copyright (C) 2026 Micca Dev
//
// Everything the installer and uninstaller do apart from drawing their windows. Copying keeps a
// journal, so Cancel can put everything back.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! The logic is kept apart from Windows. The registry and shortcuts sit behind the
//! [`registry::Registry`] and [`install::Shortcuts`] traits and every folder comes from
//! [`paths::KnownDirs`], so the tests run against a temporary folder and an in-memory registry.
//! [`win`] holds the real Windows calls.

pub mod assoc;
pub mod install;
pub mod paths;
pub mod payload;
pub mod registry;
#[cfg(test)]
pub(crate) mod test_support;
pub mod uninstall;
pub mod win;
pub mod winver;

/// Formats an error to sit inside one of the installer's sentences. Rust's "os error N" suffix and
/// the closing full stop are dropped.
pub fn error_text(e: &dyn std::fmt::Display) -> String {
    let mut s = e.to_string();
    while let Some(at) = s.find(" (os error ") {
        let Some(len) = s[at..].find(')') else { break };
        s.replace_range(at..=at + len, "");
    }
    s.trim_end().trim_end_matches('.').to_owned()
}

#[cfg(test)]
mod tests {
    use std::io;

    /// The code number goes wherever it appears, and the message stays.
    #[test]
    fn shown_errors_have_no_os_error_number() {
        let denied = io::Error::from_raw_os_error(5);
        assert!(denied.to_string().contains("(os error 5)"), "{denied}");
        let wrapped = io::Error::new(denied.kind(), format!(r"C:\Apps\stompdeck.exe: {denied}"));
        let shown = super::error_text(&wrapped);
        assert!(shown.starts_with(r"C:\Apps\stompdeck.exe: ") && !shown.contains("os error"), "{shown}");
        assert!(!shown.ends_with('.'), "{shown}");
        assert_eq!(super::error_text(&"a (os error 2); b (os error 3)."), "a; b");
        assert_eq!(super::error_text(&"plain"), "plain");
    }
}
