// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — supported Windows versions
// Copyright (C) 2026 Micca Dev
//
// Stompdeck Editor supports Windows 11 and newer. The setup checks the Windows version first and
// installs nothing on an older one. This file decides which versions pass and how the message
// names them.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

/// The first build of Windows 11, which still reports itself as version 10.0.
const MIN_BUILD: u32 = 22000;

/// A Windows version as Windows reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowsVersion {
    /// Major version, which is 10 for both Windows 10 and 11.
    pub major: u32,
    /// Minor version.
    pub minor: u32,
    /// Build number. Windows 11 starts at build 22000.
    pub build: u32,
}

impl WindowsVersion {
    /// Whether this is Windows 11 or newer.
    pub fn supported(&self) -> bool {
        self.major > 10 || (self.major == 10 && self.build >= MIN_BUILD)
    }

    /// The name people know it by, such as Windows 10.
    pub fn name(&self) -> String {
        match (self.major, self.minor) {
            (10, 0) if self.build >= MIN_BUILD => "Windows 11".into(),
            (10, 0) => "Windows 10".into(),
            (6, 3) => "Windows 8.1".into(),
            (6, 2) => "Windows 8".into(),
            (6, 1) => "Windows 7".into(),
            (major, minor) => format!("Windows {major}.{minor}"),
        }
    }

    /// The line naming the version found, for the message.
    pub fn found(&self) -> String {
        format!(
            "This computer has {} (version {}.{}, build {}).",
            self.name(),
            self.major,
            self.minor,
            self.build
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(major: u32, minor: u32, build: u32) -> WindowsVersion {
        WindowsVersion { major, minor, build }
    }

    /// Windows 10 is refused, while Windows 11 and later versions pass.
    #[test]
    fn only_windows_11_and_newer_pass() {
        assert!(!v(10, 0, 19045).supported());
        assert!(!v(10, 0, 21999).supported());
        assert!(v(10, 0, 22000).supported());
        assert!(v(10, 0, 26100).supported());
        assert!(v(11, 0, 1000).supported(), "a later major version");
        assert!(!v(6, 3, 9600).supported());
        assert!(!v(6, 1, 7601).supported());
    }

    #[test]
    fn versions_are_named_as_people_know_them() {
        assert_eq!(v(10, 0, 19045).name(), "Windows 10");
        assert_eq!(v(10, 0, 22000).name(), "Windows 11");
        assert_eq!(v(10, 0, 26100).name(), "Windows 11");
        assert_eq!(v(6, 3, 9600).name(), "Windows 8.1");
        assert_eq!(v(6, 1, 7601).name(), "Windows 7");
        assert_eq!(v(12, 1, 30000).name(), "Windows 12.1");
        assert_eq!(v(10, 0, 19045).found(), "This computer has Windows 10 (version 10.0, build 19045).");
    }
}
