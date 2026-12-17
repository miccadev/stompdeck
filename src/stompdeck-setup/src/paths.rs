// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — install locations
// Copyright (C) 2026 Micca Dev
//
// Where the app and its shortcuts go for each install scope, and which folders the user may not
// pick. The Windows folders come in as a `KnownDirs` value, so tests can point everything at a
// temporary folder.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::path::{Component, Path, PathBuf};

/// Name of the install folder inside Programs or Program Files.
pub const FOLDER_NAME: &str = "Stompdeck Editor";
/// Start menu and desktop shortcut file name.
const SHORTCUT_NAME: &str = "Stompdeck Editor.lnk";
/// The app's settings and log folder under `%LOCALAPPDATA%`. An install never touches it.
const SETTINGS_FOLDER: &str = "Stompdeck";
/// The uninstaller written next to the app.
pub const UNINSTALLER: &str = "uninstall.exe";
/// The update-check choice the app reads at its first start.
pub const INSTALL_DEFAULTS: &str = "install-defaults.json";

/// Who the app is installed for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scope {
    /// Only the current user. Needs no administrator rights and keeps the uninstall entry in HKCU.
    User,
    /// Every user of the computer. Goes into Program Files, needs administrator rights and keeps
    /// the uninstall entry in HKLM.
    AllUsers,
}

/// The Windows folders the installer needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownDirs {
    /// `%LOCALAPPDATA%`.
    pub local_app_data: PathBuf,
    /// The 64-bit `C:\Program Files`.
    pub program_files: PathBuf,
    /// The user's Start menu programs folder.
    pub user_programs: PathBuf,
    /// The Start menu programs folder of all users.
    pub common_programs: PathBuf,
    /// The user's desktop.
    pub user_desktop: PathBuf,
    /// The desktop shared by all users.
    pub common_desktop: PathBuf,
    /// The Windows folder.
    pub windows: PathBuf,
}

impl KnownDirs {
    /// The suggested install folder.
    pub fn default_dir(&self, scope: Scope) -> PathBuf {
        match scope {
            Scope::User => self.local_app_data.join("Programs").join(FOLDER_NAME),
            Scope::AllUsers => self.program_files.join(FOLDER_NAME),
        }
    }

    /// The Start menu shortcut.
    pub fn start_menu_shortcut(&self, scope: Scope) -> PathBuf {
        match scope {
            Scope::User => self.user_programs.join(SHORTCUT_NAME),
            Scope::AllUsers => self.common_programs.join(SHORTCUT_NAME),
        }
    }

    /// The desktop shortcut.
    pub fn desktop_shortcut(&self, scope: Scope) -> PathBuf {
        match scope {
            Scope::User => self.user_desktop.join(SHORTCUT_NAME),
            Scope::AllUsers => self.common_desktop.join(SHORTCUT_NAME),
        }
    }

    /// The app's settings and log folder, `%LOCALAPPDATA%\Stompdeck`.
    pub fn settings_dir(&self) -> PathBuf {
        self.local_app_data.join(SETTINGS_FOLDER)
    }
}

/// Why a folder cannot be used for the install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderProblem {
    /// No folder given.
    Empty,
    /// Not a full path on a lettered drive, such as a relative path, a share or a device path.
    NotAbsolute,
    /// The top of a drive.
    DriveRoot,
    /// A Windows or shared folder itself, such as Program Files or AppData\Local.
    SystemFolder,
    /// A name with a character Windows does not allow, or ending in a space or dot.
    InvalidName,
    /// A file of that name exists.
    IsAFile,
}

impl FolderProblem {
    /// The line shown under the folder field.
    pub fn message(&self) -> &'static str {
        match self {
            FolderProblem::Empty => "Choose a folder.",
            FolderProblem::NotAbsolute => "Enter a full path, such as C:\\Apps\\Stompdeck Editor.",
            FolderProblem::DriveRoot => "Choose a folder, not the top of a drive.",
            FolderProblem::SystemFolder => "This is a Windows folder. Choose a folder of its own inside it.",
            FolderProblem::InvalidName => "The path contains a character Windows does not allow in names.",
            FolderProblem::IsAFile => "A file with this name exists. Choose a folder.",
        }
    }
}

/// Checks whether `dir` can be the install folder. The app's files go straight into it.
pub fn check_folder(dir: &Path, dirs: &KnownDirs) -> Result<(), FolderProblem> {
    let text = dir.as_os_str().to_string_lossy();
    if text.trim().is_empty() {
        return Err(FolderProblem::Empty);
    }
    // Only drive-letter paths, never network shares or device paths.
    let mut comps = dir.components();
    match (comps.next(), comps.next()) {
        (Some(Component::Prefix(p)), Some(Component::RootDir))
            if matches!(p.kind(), std::path::Prefix::Disk(_)) => {}
        _ => return Err(FolderProblem::NotAbsolute),
    }
    let names: Vec<_> = comps.collect();
    if names.is_empty() {
        return Err(FolderProblem::DriveRoot);
    }
    for c in &names {
        let Component::Normal(n) = c else { return Err(FolderProblem::InvalidName) };
        let n = n.to_string_lossy();
        let bad =
            n.chars().any(|c| matches!(c, '<' | '>' | ':' | '"' | '/' | '|' | '?' | '*') || (c as u32) < 32);
        if bad || n.ends_with(' ') || n.ends_with('.') {
            return Err(FolderProblem::InvalidName);
        }
    }
    let system = [
        dirs.program_files.clone(),
        dirs.local_app_data.clone(),
        dirs.local_app_data.join("Programs"),
        dirs.windows.clone(),
        dirs.user_programs.clone(),
        dirs.common_programs.clone(),
        dirs.user_desktop.clone(),
        dirs.common_desktop.clone(),
        dirs.settings_dir(),
    ];
    let inside_windows = dir
        .to_string_lossy()
        .to_lowercase()
        .starts_with(&format!("{}\\", dirs.windows.to_string_lossy().trim_end_matches('\\').to_lowercase()));
    if system.iter().any(|s| same_path(dir, s)) || inside_windows {
        return Err(FolderProblem::SystemFolder);
    }
    if dir.is_file() {
        return Err(FolderProblem::IsAFile);
    }
    Ok(())
}

/// Turns the text of the folder field into a path. Surrounding spaces and trailing separators go,
/// but a drive root keeps its separator so that it still names the root.
pub fn folder_from_text(text: &str) -> PathBuf {
    let text = text.trim();
    let trimmed = text.trim_end_matches(['\\', '/']);
    let drive_only = trimmed.len() == 2 && trimmed.ends_with(':');
    if drive_only && trimmed.len() < text.len() {
        PathBuf::from(format!("{trimmed}\\"))
    } else if trimmed.is_empty() {
        PathBuf::from(text)
    } else {
        PathBuf::from(trimmed)
    }
}

/// Compares two Windows paths, ignoring letter case and a trailing separator.
pub fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase();
    norm(a) == norm(b)
}

/// A size in whole megabytes, rounded up, such as "12 MB".
pub fn megabytes(bytes: u64) -> String {
    format!("{} MB", bytes.div_ceil(1_000_000))
}

/// Free space rounded the way Explorer shows it, such as "412 GB" or "850 MB".
pub fn free_space(bytes: u64) -> String {
    if bytes >= 10_000_000_000 {
        format!("{} GB", bytes / 1_000_000_000)
    } else if bytes >= 1_000_000_000 {
        format!("{:.1} GB", bytes as f64 / 1e9)
    } else {
        format!("{} MB", bytes / 1_000_000)
    }
}

/// The drive of `dir` as Windows writes it, such as "C:".
pub fn drive_of(dir: &Path) -> Option<String> {
    match dir.components().next()? {
        Component::Prefix(p) => match p.kind() {
            std::path::Prefix::Disk(d) | std::path::Prefix::VerbatimDisk(d) => {
                Some(format!("{}:", d as char))
            }
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::dirs_under;

    /// A typed trailing separator is dropped, but a drive root stays a root.
    #[test]
    fn a_typed_folder_loses_its_trailing_separator() {
        let f = |s: &str| folder_from_text(s).into_os_string().into_string().unwrap();
        assert_eq!(f(r" C:\Apps\Stompdeck Editor\ "), r"C:\Apps\Stompdeck Editor");
        assert_eq!(f(r"C:\Apps\Stompdeck Editor\\/"), r"C:\Apps\Stompdeck Editor");
        assert_eq!(f(r"C:\Apps\Stompdeck Editor"), r"C:\Apps\Stompdeck Editor");
        assert_eq!(f(r"D:\"), r"D:\");
        assert_eq!(f(r"D:\\"), r"D:\");
        assert_eq!(f("D:"), "D:", "no separator is added");
        assert_eq!(f("  "), "");
        let d = dirs_under(Path::new(r"C:\Fake"));
        assert_eq!(check_folder(&folder_from_text(r"E:\"), &d), Err(FolderProblem::DriveRoot));
    }

    #[test]
    fn default_folders_follow_the_scope() {
        let d = dirs_under(Path::new(r"C:\Fake"));
        assert_eq!(d.default_dir(Scope::User), Path::new(r"C:\Fake\Local\Programs\Stompdeck Editor"));
        assert_eq!(d.default_dir(Scope::AllUsers), Path::new(r"C:\Fake\Program Files\Stompdeck Editor"));
        assert_eq!(d.start_menu_shortcut(Scope::User), Path::new(r"C:\Fake\StartUser\Stompdeck Editor.lnk"));
        assert_eq!(
            d.start_menu_shortcut(Scope::AllUsers),
            Path::new(r"C:\Fake\StartAll\Stompdeck Editor.lnk")
        );
        assert_eq!(d.desktop_shortcut(Scope::User), Path::new(r"C:\Fake\DesktopUser\Stompdeck Editor.lnk"));
        assert_eq!(
            d.desktop_shortcut(Scope::AllUsers),
            Path::new(r"C:\Fake\DesktopAll\Stompdeck Editor.lnk")
        );
        assert_eq!(d.settings_dir(), Path::new(r"C:\Fake\Local\Stompdeck"));
    }

    #[test]
    fn folder_choice_is_checked() {
        let d = dirs_under(Path::new(r"C:\Fake"));
        let ok = |s: &str| check_folder(Path::new(s), &d);
        assert_eq!(ok(r"C:\Fake\Local\Programs\Stompdeck Editor"), Ok(()));
        assert_eq!(ok(r"D:\Apps\Stompdeck"), Ok(()));
        assert_eq!(ok(""), Err(FolderProblem::Empty));
        assert_eq!(ok(r"Apps\Stompdeck"), Err(FolderProblem::NotAbsolute));
        assert_eq!(ok(r"\\server\share\Stompdeck"), Err(FolderProblem::NotAbsolute));
        assert_eq!(ok(r"C:\"), Err(FolderProblem::DriveRoot));
        assert_eq!(ok(r"C:\Fake\Program Files"), Err(FolderProblem::SystemFolder));
        assert_eq!(ok(r"c:\fake\program files\"), Err(FolderProblem::SystemFolder));
        assert_eq!(ok(r"C:\Fake\Local"), Err(FolderProblem::SystemFolder));
        assert_eq!(ok(r"C:\Fake\Local\Stompdeck"), Err(FolderProblem::SystemFolder), "the settings folder");
        assert_eq!(ok(r"C:\Fake\Windows\Stompdeck"), Err(FolderProblem::SystemFolder));
        assert_eq!(ok(r"C:\Apps\Stomp|deck"), Err(FolderProblem::InvalidName));
        assert_eq!(ok(r"C:\Apps\Stompdeck."), Err(FolderProblem::InvalidName));
        assert_eq!(ok(r"C:\Apps\..\Stompdeck"), Err(FolderProblem::InvalidName));
    }

    #[test]
    fn sizes_read_like_explorer() {
        assert_eq!(megabytes(11_200_000), "12 MB");
        assert_eq!(megabytes(0), "0 MB");
        assert_eq!(free_space(412_345_678_901), "412 GB");
        assert_eq!(free_space(3_456_000_000), "3.5 GB");
        assert_eq!(free_space(850_000_000), "850 MB");
        assert_eq!(drive_of(Path::new(r"D:\Apps")).as_deref(), Some("D:"));
        assert_eq!(drive_of(Path::new(r"Apps")), None);
    }
}
