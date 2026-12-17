// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — the file dialog on the real disk
// Copyright (C) 2026 Micca Dev
//
// Lists folders with Windows' hidden and system marks, follows shortcuts to folders, names the
// drives and known folders, and writes dates in the user's own format. Errors come back as plain
// messages for the dialog's amber line.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! The file dialog's `FileSystem` on the real disk.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::fs::{Entry, FileSystem, Place, PlaceIcon, Places};

/// The real disk.
pub struct RealFs;

/// Shortcuts larger than this are not read. A real one is a few KB.
const LNK_MAX: u64 = 64 * 1024;

impl FileSystem for RealFs {
    fn list(&self, dir: &Path) -> Result<Vec<Entry>, String> {
        no_drive_popups();
        let rd = std::fs::read_dir(root_safe(dir)).map_err(|e| words(&e, dir))?;
        let mut out = Vec::new();
        for item in rd.flatten() {
            let Ok(meta) = item.metadata() else { continue };
            let name = item.file_name().to_string_lossy().into_owned();
            let path = item.path();
            let (is_dir, hidden) = kinds(&meta);
            let modified = meta.modified().ok();
            let mut entry = Entry {
                name,
                path,
                is_dir,
                size: (!is_dir).then_some(meta.len()),
                modified,
                modified_text: modified.map(format_time).unwrap_or_default(),
                hidden,
                link: false,
            };
            if !is_dir
                && entry.name.to_ascii_lowercase().ends_with(".lnk")
                && meta.len() <= LNK_MAX
                && let Some(target) = std::fs::read(&entry.path).ok().and_then(|b| lnk_target(&b))
                && target.is_dir()
            {
                entry.name.truncate(entry.name.len() - 4);
                entry.path = target;
                entry.is_dir = true;
                entry.size = None;
                entry.link = true;
            }
            out.push(entry);
        }
        Ok(out)
    }

    fn places(&self) -> Places {
        no_drive_popups();
        let known = [
            (PlaceIcon::Desktop, "Desktop", win::DESKTOP),
            (PlaceIcon::Documents, "Documents", win::DOCUMENTS),
            (PlaceIcon::Downloads, "Downloads", win::DOWNLOADS),
            (PlaceIcon::Music, "Music", win::MUSIC),
        ]
        .into_iter()
        .filter_map(|(icon, label, id)| {
            let path = win::known_folder(&id)?;
            path.is_dir().then(|| Place { label: label.into(), path, icon })
        })
        .collect();
        let mut drives = win::drives();
        if let Some(od) = std::env::var_os("OneDrive").map(PathBuf::from).filter(|p| p.is_dir()) {
            drives.push(Place { label: "OneDrive".into(), path: od, icon: PlaceIcon::Cloud });
        }
        Places { known, drives }
    }

    fn is_dir(&self, p: &Path) -> bool {
        root_safe(p).is_dir()
    }

    fn is_file(&self, p: &Path) -> bool {
        root_safe(p).is_file()
    }

    fn create_dir(&self, p: &Path) -> Result<(), String> {
        std::fs::create_dir(p).map_err(|e| words(&e, p))
    }

    fn create_dir_all(&self, p: &Path) -> Result<(), String> {
        std::fs::create_dir_all(p).map_err(|e| words(&e, p))
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<(), String> {
        if to.exists() && !same_item(from, to) {
            let name = to.file_name().unwrap_or_default().to_string_lossy();
            return Err(format!("“{name}” already exists."));
        }
        std::fs::rename(from, to).map_err(|e| words(&e, from))
    }
}

/// `C:` names the current folder on drive C, but the dialog always means its root.
fn root_safe(p: &Path) -> PathBuf {
    let s = p.as_os_str().to_string_lossy();
    if s.len() == 2 && s.ends_with(':') { PathBuf::from(format!("{s}\\")) } else { p.to_path_buf() }
}

/// A rename that only changes the case of a name targets the same item.
fn same_item(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// Whether an item is a folder, and whether it is hidden or a system file.
fn kinds(meta: &std::fs::Metadata) -> (bool, bool) {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const HIDDEN: u32 = 0x2;
        const SYSTEM: u32 = 0x4;
        const DIRECTORY: u32 = 0x10;
        let a = meta.file_attributes();
        (a & DIRECTORY != 0, a & (HIDDEN | SYSTEM) != 0)
    }
    #[cfg(not(windows))]
    {
        (meta.is_dir(), false)
    }
}

/// Turns an I/O error on `path` into a message for the amber line.
pub fn words(e: &std::io::Error, path: &Path) -> String {
    let p = path.display();
    match e.raw_os_error() {
        Some(5) => format!("No access to “{p}”."),
        Some(21) => format!("The drive is not ready: “{p}”."),
        Some(2 | 3) => format!("“{p}” was not found."),
        Some(53 | 64 | 67 | 1231) => format!("The network path “{p}” cannot be reached."),
        _ => match e.kind() {
            std::io::ErrorKind::PermissionDenied => format!("No access to “{p}”."),
            std::io::ErrorKind::NotFound => format!("“{p}” was not found."),
            _ => format!("“{p}” cannot be read: {e}."),
        },
    }
}

/// Stops Windows from asking for a disk while this thread looks at drives.
fn no_drive_popups() {
    #[cfg(windows)]
    win::fail_critical_errors();
}

/// Reads the local or network path a Windows shortcut leads to from its link information.
/// `None` for anything else, including files that are not shortcuts.
pub fn lnk_target(b: &[u8]) -> Option<PathBuf> {
    let u32_at = |o: usize| -> Option<u32> { Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?)) };
    let u16_at = |o: usize| -> Option<u16> { Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?)) };
    // The header is 0x4C bytes long and carries the shell link class id.
    if u32_at(0)? != 0x4C || u32_at(4)? != 0x0002_1401 {
        return None;
    }
    let flags = u32_at(0x14)?;
    let mut off = 0x4C;
    if flags & 0x1 != 0 {
        off += 2 + usize::from(u16_at(off)?);
    }
    if flags & 0x2 == 0 {
        return None;
    }
    let li = off;
    let header = u32_at(li + 4)? as usize;
    let li_flags = u32_at(li + 8)?;
    let field = |n: usize| u32_at(li + 12 + 4 * n).map(|v| v as usize);
    let (local_base, net_link, suffix) = (field(1)?, field(2)?, field(3)?);
    let unicode = header >= 0x24;
    let suffix = if unicode && let Some(o) = field(5).filter(|o| *o != 0) {
        wide(b, li + o)?
    } else {
        ansi(b, li + suffix)?
    };
    let base = if li_flags & 0x1 != 0 {
        match field(4).filter(|o| unicode && *o != 0) {
            Some(o) => wide(b, li + o)?,
            None => ansi(b, li + local_base)?,
        }
    } else if li_flags & 0x2 != 0 {
        let cn = li + net_link;
        let net_name = u32_at(cn + 8)? as usize;
        let mut net = if net_name > 0x14 {
            let o = u32_at(cn + 20)? as usize;
            wide(b, cn + o)?
        } else {
            ansi(b, cn + net_name)?
        };
        if !suffix.is_empty() && !net.ends_with('\\') {
            net.push('\\');
        }
        net
    } else {
        return None;
    };
    let path = format!("{base}{suffix}");
    (!path.is_empty()).then(|| PathBuf::from(path))
}

/// NUL-terminated 8-bit string at `o`, with bytes above 127 read as Latin-1.
fn ansi(b: &[u8], o: usize) -> Option<String> {
    let rest = b.get(o..)?;
    let end = rest.iter().position(|c| *c == 0)?;
    Some(rest[..end].iter().map(|c| char::from(*c)).collect())
}

/// NUL-terminated UTF-16 string at `o`.
fn wide(b: &[u8], o: usize) -> Option<String> {
    let rest = b.get(o..)?;
    let units: Vec<u16> =
        rest.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|u| *u != 0).collect();
    (rest.len() >= units.len() * 2 + 2).then(|| String::from_utf16_lossy(&units))
}

/// Formats `t` in the user's short date and time format.
pub fn format_time(t: SystemTime) -> String {
    #[cfg(windows)]
    {
        win::format_time(t).unwrap_or_default()
    }
    #[cfg(not(windows))]
    {
        let secs = t.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        format!("{} min", secs / 60)
    }
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::path::PathBuf;
    use std::time::SystemTime;

    use super::super::fs::{Place, PlaceIcon};

    pub use crate::win::{DESKTOP, DOCUMENTS, DOWNLOADS, MUSIC, known_folder};
    use crate::win::{SystemTime as SystemTime16, wide};

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLogicalDrives() -> u32;
        fn GetDriveTypeW(root: *const u16) -> u32;
        fn GetVolumeInformationW(
            root: *const u16,
            name: *mut u16,
            name_len: u32,
            serial: *mut u32,
            max_component: *mut u32,
            flags: *mut u32,
            fs_name: *mut u16,
            fs_name_len: u32,
        ) -> i32;
        fn SetThreadErrorMode(mode: u32, old: *mut u32) -> i32;
        fn FileTimeToSystemTime(ft: *const u64, st: *mut SystemTime16) -> i32;
        fn SystemTimeToTzSpecificLocalTime(
            tz: *const c_void,
            utc: *const SystemTime16,
            local: *mut SystemTime16,
        ) -> i32;
        fn GetDateFormatEx(
            locale: *const u16,
            flags: u32,
            st: *const SystemTime16,
            format: *const u16,
            out: *mut u16,
            len: i32,
            calendar: *const u16,
        ) -> i32;
        fn GetTimeFormatEx(
            locale: *const u16,
            flags: u32,
            st: *const SystemTime16,
            format: *const u16,
            out: *mut u16,
            len: i32,
        ) -> i32;
    }

    fn from_buf(buf: &[u16]) -> String {
        let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    }

    /// Turns off the message box asking for a disk on this thread, so an empty drive fails quietly.
    pub fn fail_critical_errors() {
        const SEM_FAILCRITICALERRORS: u32 = 0x1;
        // SAFETY: the old mode is not needed, and a null pointer for it is allowed.
        unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, std::ptr::null_mut()) };
    }

    /// Every drive letter with its label as Windows shows it, such as `Local Disk (C:)`.
    pub fn drives() -> Vec<Place> {
        // SAFETY: no arguments.
        let mask = unsafe { GetLogicalDrives() };
        (0..26u8)
            .filter(|i| mask & (1 << i) != 0)
            .map(|i| {
                let letter = char::from(b'A' + i);
                let root = format!("{letter}:\\");
                let wroot = wide(&root);
                // SAFETY: `wroot` is a NUL-terminated root path.
                let kind = unsafe { GetDriveTypeW(wroot.as_ptr()) };
                let mut name = [0u16; 261];
                // SAFETY: the name buffer's length is passed with it, and unused outputs are null.
                let ok = unsafe {
                    GetVolumeInformationW(
                        wroot.as_ptr(),
                        name.as_mut_ptr(),
                        name.len() as u32,
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        0,
                    )
                };
                let label = if ok != 0 { from_buf(&name) } else { String::new() };
                let label = if label.trim().is_empty() {
                    match kind {
                        2 => "USB Drive",
                        4 => "Network Drive",
                        5 => "CD Drive",
                        6 => "RAM Disk",
                        _ => "Local Disk",
                    }
                    .to_owned()
                } else {
                    label
                };
                Place {
                    label: format!("{label} ({letter}:)"),
                    path: PathBuf::from(root),
                    icon: PlaceIcon::Drive,
                }
            })
            .collect()
    }

    /// `t` as local date and time in the user's short date and time format.
    pub fn format_time(t: SystemTime) -> Option<String> {
        // A FILETIME counts 100 ns steps since 1601-01-01 UTC.
        let since = t.duration_since(SystemTime::UNIX_EPOCH).ok()?;
        let ft: u64 = (since.as_secs() + 11_644_473_600) * 10_000_000 + u64::from(since.subsec_nanos() / 100);
        let (mut utc, mut local) = (SystemTime16::default(), SystemTime16::default());
        // SAFETY: a FILETIME is a little-endian u64 in memory, and both pointers are valid.
        if unsafe { FileTimeToSystemTime(&ft, &mut utc) } == 0 {
            return None;
        }
        // SAFETY: null selects the current time zone, and both pointers are valid.
        if unsafe { SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) } == 0 {
            return None;
        }
        const DATE_SHORTDATE: u32 = 0x1;
        const TIME_NOSECONDS: u32 = 0x2;
        let (mut d, mut h) = ([0u16; 80], [0u16; 80]);
        // SAFETY: a null locale is the user's default, and each buffer's length is passed with it.
        let nd = unsafe {
            GetDateFormatEx(
                std::ptr::null(),
                DATE_SHORTDATE,
                &local,
                std::ptr::null(),
                d.as_mut_ptr(),
                d.len() as i32,
                std::ptr::null(),
            )
        };
        // SAFETY: as above.
        let nt = unsafe {
            GetTimeFormatEx(
                std::ptr::null(),
                TIME_NOSECONDS,
                &local,
                std::ptr::null(),
                h.as_mut_ptr(),
                h.len() as i32,
            )
        };
        (nd > 0 && nt > 0).then(|| format!("{} {}", from_buf(&d), from_buf(&h)))
    }
}

#[cfg(not(windows))]
mod win {
    use std::path::PathBuf;

    use super::super::fs::Place;

    /// Stand-in for a known-folder id off Windows.
    pub struct Guid;
    pub const DESKTOP: Guid = Guid;
    pub const DOCUMENTS: Guid = Guid;
    pub const DOWNLOADS: Guid = Guid;
    pub const MUSIC: Guid = Guid;

    /// Known folders exist only on Windows.
    pub fn known_folder(_: &Guid) -> Option<PathBuf> {
        None
    }

    /// Drives are listed only on Windows.
    pub fn drives() -> Vec<Place> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a shortcut the way Windows writes it, with a local path and an empty common path
    /// suffix in its link information. With `unicode` the path is also stored as UTF-16.
    fn shortcut(path: &str, unicode: bool, idlist: bool) -> Vec<u8> {
        let mut b = vec![0u8; 0x4C];
        b[0..4].copy_from_slice(&0x4Cu32.to_le_bytes());
        b[4..8].copy_from_slice(&0x0002_1401u32.to_le_bytes());
        let flags: u32 = 0x2 | u32::from(idlist);
        b[0x14..0x18].copy_from_slice(&flags.to_le_bytes());
        b[0x18..0x1C].copy_from_slice(&0x10u32.to_le_bytes());
        if idlist {
            b.extend_from_slice(&4u16.to_le_bytes());
            b.extend_from_slice(&[1, 2, 3, 4]);
        }
        let header: u32 = if unicode { 0x24 } else { 0x1C };
        let mut tail = Vec::new();
        let ansi_at = header as usize;
        tail.extend(path.bytes());
        tail.push(0);
        let suffix_at = ansi_at + tail.len();
        tail.push(0);
        let (mut wide_at, mut wsuffix_at) = (0usize, 0usize);
        if unicode {
            wide_at = header as usize + tail.len();
            for u in path.encode_utf16() {
                tail.extend_from_slice(&u.to_le_bytes());
            }
            tail.extend_from_slice(&[0, 0]);
            wsuffix_at = header as usize + tail.len();
            tail.extend_from_slice(&[0, 0]);
        }
        let mut li = Vec::new();
        let total = header as usize + tail.len();
        li.extend_from_slice(&(total as u32).to_le_bytes());
        li.extend_from_slice(&header.to_le_bytes());
        li.extend_from_slice(&1u32.to_le_bytes()); // VolumeIDAndLocalBasePath
        li.extend_from_slice(&0u32.to_le_bytes()); // volume id, never read
        li.extend_from_slice(&(ansi_at as u32).to_le_bytes());
        li.extend_from_slice(&0u32.to_le_bytes());
        li.extend_from_slice(&(suffix_at as u32).to_le_bytes());
        if unicode {
            li.extend_from_slice(&(wide_at as u32).to_le_bytes());
            li.extend_from_slice(&(wsuffix_at as u32).to_le_bytes());
        }
        li.extend(tail);
        b.extend(li);
        b
    }

    #[test]
    fn shortcut_targets_are_read() {
        assert_eq!(lnk_target(&shortcut(r"D:\Gigs", false, false)), Some(PathBuf::from(r"D:\Gigs")));
        assert_eq!(lnk_target(&shortcut(r"D:\Gigs", false, true)), Some(PathBuf::from(r"D:\Gigs")));
        assert_eq!(lnk_target(&shortcut(r"D:\Übungen", true, true)), Some(PathBuf::from(r"D:\Übungen")));
        assert_eq!(lnk_target(b"not a shortcut"), None);
        let mut cut = shortcut(r"D:\Gigs", true, false);
        cut.truncate(0x60);
        assert_eq!(lnk_target(&cut), None, "cut short");
    }

    #[test]
    fn errors_in_words() {
        let p = Path::new(r"Z:\x");
        assert!(words(&std::io::Error::from_raw_os_error(5), p).starts_with("No access"));
        assert!(words(&std::io::Error::from_raw_os_error(21), p).contains("not ready"));
        assert!(words(&std::io::Error::from_raw_os_error(3), p).contains("was not found"));
        assert!(words(&std::io::Error::from_raw_os_error(53), p).contains("network path"));
    }

    /// Works on the real disk, inside a folder of the temp folder only. Covers sizes, hidden
    /// files, a shortcut to a folder, New folder and rename.
    #[cfg(windows)]
    #[test]
    fn real_disk_in_the_temp_folder() {
        use std::os::windows::fs::OpenOptionsExt;
        let root = std::env::temp_dir().join(format!("stompdeck-file-dialog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("Gig")).unwrap();
        std::fs::write(root.join("Copper Sky.rp360p"), [0u8; 1234]).unwrap();
        let hidden = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .attributes(0x2)
            .open(root.join("desktop.ini"));
        drop(hidden.unwrap());
        let gig = root.join("Gig").to_string_lossy().into_owned();
        std::fs::write(root.join("To gig.lnk"), shortcut(&gig, true, false)).unwrap();

        let fs = RealFs;
        let mut items = fs.list(&root).unwrap();
        items.sort_by(|a, b| a.name.cmp(&b.name));
        let seen: Vec<(&str, bool, Option<u64>, bool, bool)> =
            items.iter().map(|e| (e.name.as_str(), e.is_dir, e.size, e.hidden, e.link)).collect();
        assert_eq!(
            seen,
            [
                ("Copper Sky.rp360p", false, Some(1234), false, false),
                ("Gig", true, None, false, false),
                ("To gig", true, None, false, true),
                ("desktop.ini", false, Some(0), true, false),
            ]
        );
        assert!(
            items.iter().all(|e| e.modified.is_some() && e.modified_text.chars().any(|c| c.is_ascii_digit()))
        );
        assert_eq!(items[2].path, root.join("Gig"), "the shortcut leads to its folder");

        fs.create_dir(&root.join("New folder")).unwrap();
        assert!(fs.create_dir(&root.join("New folder")).is_err());
        let taken = fs.rename(&root.join("New folder"), &root.join("Gig")).unwrap_err();
        assert_eq!(taken, "\u{201c}Gig\u{201d} already exists.");
        fs.rename(&root.join("New folder"), &root.join("new FOLDER")).unwrap();
        fs.rename(&root.join("new FOLDER"), &root.join("Covers")).unwrap();
        assert!(fs.is_dir(&root.join("Covers")) && !fs.is_dir(&root.join("new FOLDER")));
        assert!(fs.list(&root.join("Missing")).unwrap_err().contains("Missing"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
