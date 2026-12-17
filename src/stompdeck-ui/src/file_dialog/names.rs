// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — file names and paths in the file dialog
// Copyright (C) 2026 Micca Dev
//
// The rules a file or folder name must follow on Windows, the type names and sizes the list
// shows, the order of names, the address bar's segments and how a typed path is read.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Name rules, type names, sizes, name order and address-bar paths of the file dialog.

use std::cmp::Ordering;
use std::path::{Component, Path, PathBuf, Prefix};

use super::fs::Place;

/// Characters Windows does not allow in a name.
pub const INVALID: &[char] = &['\\', '/', ':', '*', '?', '"', '<', '>', '|'];

/// Why `name` cannot be used, shown in red under a name field. `None` when it is fine.
pub fn name_problem(name: &str) -> Option<String> {
    let n = name.trim();
    if n.is_empty() {
        return Some("Enter a name.".into());
    }
    if n.chars().any(|c| INVALID.contains(&c) || c.is_control()) {
        return Some("A name can't contain any of these characters: \\ / : * ? \" < > |".into());
    }
    if n.chars().count() > 255 {
        return Some("The name is too long.".into());
    }
    if n.ends_with('.') {
        return Some("A name can't end with a dot.".into());
    }
    let stem = n.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit()
            && stem.as_bytes()[3] != b'0');
    if reserved {
        return Some(format!("“{stem}” is reserved by Windows. Choose another name."));
    }
    None
}

/// Whether two folder paths name the same place, ignoring case and a trailing `\`.
pub fn same_path(a: &Path, b: &Path) -> bool {
    let k = |p: &Path| p.to_string_lossy().trim_end_matches('\\').to_lowercase();
    k(a) == k(b)
}

/// Adds extension `ext`, given without the dot, to `name` unless it already has it.
pub fn with_extension(name: &str, ext: &str) -> String {
    let n = name.trim();
    if ext.is_empty() || n.to_ascii_lowercase().ends_with(&format!(".{}", ext.to_ascii_lowercase())) {
        n.to_owned()
    } else {
        format!("{n}.{ext}")
    }
}

/// Lower-case extension of a name, without the dot.
pub fn extension(name: &str) -> String {
    Path::new(name).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// Text of the Type column.
pub fn type_name(name: &str, is_dir: bool) -> String {
    if is_dir {
        return "File folder".into();
    }
    match extension(name).as_str() {
        "rp360p" => "Stompdeck preset".into(),
        "rp360b" => "Stompdeck bank".into(),
        "lnk" => "Shortcut".into(),
        "" => "File".into(),
        e => format!("{} File", e.to_ascii_uppercase()),
    }
}

/// Text of the Size column, in whole KB rounded up as Windows shows it.
pub fn size_text(bytes: u64) -> String {
    let kb = bytes.div_ceil(1024);
    let digits = kb.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('\u{202f}');
        }
        out.push(c);
    }
    format!("{out} KB")
}

/// Orders names as Windows lists them. Case is ignored and runs of digits compare by value, so
/// `Take 2` comes before `Take 10`.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut s = String::new();
                    while let Some(c) = it.peek().copied().filter(char::is_ascii_digit) {
                        s.push(c);
                        it.next();
                    }
                    s
                };
                let (n, m) = (take(&mut x), take(&mut y));
                let (n, m) = (n.trim_start_matches('0'), m.trim_start_matches('0'));
                let o = n.len().cmp(&m.len()).then_with(|| n.cmp(m));
                if o != Ordering::Equal {
                    return o;
                }
            }
            (Some(c), Some(d)) => {
                let o = c.to_lowercase().cmp(d.to_lowercase());
                if o != Ordering::Equal {
                    return o;
                }
                x.next();
                y.next();
            }
        }
    }
}

/// Where the dialog is, either a folder or This PC with the drives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Loc {
    ThisPc,
    Dir(PathBuf),
}

impl Loc {
    /// The folder, or `None` for This PC.
    pub fn dir(&self) -> Option<&Path> {
        match self {
            Loc::Dir(p) => Some(p),
            Loc::ThisPc => None,
        }
    }

    /// The folder one up. A drive root goes to This PC, and a network share goes nowhere.
    pub fn up(&self) -> Option<Loc> {
        let d = self.dir()?;
        match d.parent() {
            Some(p) if !p.as_os_str().is_empty() => Some(Loc::Dir(p.to_path_buf())),
            _ if is_drive_root(d) => Some(Loc::ThisPc),
            _ => None,
        }
    }

    /// Name of the place for "Search `<name>`" and the Replace question.
    pub fn name(&self) -> String {
        match self {
            Loc::ThisPc => "This PC".into(),
            Loc::Dir(p) => match p.file_name() {
                Some(n) => n.to_string_lossy().into_owned(),
                None => p.to_string_lossy().trim_end_matches('\\').to_owned(),
            },
        }
    }

    /// What the address bar shows as text.
    pub fn text(&self) -> String {
        match self {
            Loc::ThisPc => "This PC".into(),
            Loc::Dir(p) => p.to_string_lossy().into_owned(),
        }
    }
}

fn is_drive_root(p: &Path) -> bool {
    let mut c = p.components();
    matches!(c.next(), Some(Component::Prefix(x)) if matches!(x.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
        && matches!(c.next(), Some(Component::RootDir) | None)
        && c.next().is_none()
}

/// Whether `p` is `base` or inside it, ignoring case. Returns the rest of the path if so.
fn inside<'a>(p: &'a Path, base: &Path) -> Option<Vec<&'a std::ffi::OsStr>> {
    let mut pc = p.components();
    for b in base.components() {
        let c = pc.next()?;
        if c.as_os_str().to_string_lossy().to_lowercase() != b.as_os_str().to_string_lossy().to_lowercase() {
            return None;
        }
    }
    Some(pc.map(|c| c.as_os_str()).collect())
}

/// The address bar's segments from the left, each with its label and place. A path inside a known
/// folder, OneDrive or a drive starts with This PC and that place. A network share starts with
/// `\\server\share`.
pub fn segments(loc: &Loc, known: &[Place], drives: &[Place]) -> Vec<(String, Loc)> {
    let this_pc = ("This PC".to_owned(), Loc::ThisPc);
    let Loc::Dir(p) = loc else { return vec![this_pc] };
    // The deepest known folder that holds `p`.
    let best = known
        .iter()
        .chain(drives.iter().filter(|d| d.icon == super::fs::PlaceIcon::Cloud))
        .filter_map(|k| Some((k, inside(p, &k.path)?)))
        .max_by_key(|(k, _)| k.path.components().count());
    let (mut out, mut at, rest): (Vec<(String, Loc)>, PathBuf, Vec<&std::ffi::OsStr>) = match best {
        Some((k, rest)) => (vec![this_pc, (k.label.clone(), Loc::Dir(k.path.clone()))], k.path.clone(), rest),
        None => {
            let mut comps = p.components();
            let mut root = PathBuf::new();
            let mut first = String::new();
            let mut unc = false;
            if let Some(Component::Prefix(x)) = comps.clone().next() {
                comps.next();
                root.push(x.as_os_str());
                first = x.as_os_str().to_string_lossy().into_owned();
                unc = matches!(x.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..));
            }
            if let Some(Component::RootDir) = comps.clone().next() {
                comps.next();
                root.push("\\");
            }
            let label = drives
                .iter()
                .find(|d| d.path.to_string_lossy().to_lowercase() == root.to_string_lossy().to_lowercase())
                .map_or(first, |d| d.label.clone());
            let mut out = Vec::new();
            if !unc {
                out.push(this_pc);
            }
            out.push((label, Loc::Dir(root.clone())));
            (out, root, comps.map(|c| c.as_os_str()).collect())
        }
    };
    for part in rest {
        at.push(part);
        out.push((part.to_string_lossy().into_owned(), Loc::Dir(at.clone())));
    }
    out
}

/// Reads a path typed into the address bar or a name field, relative to the open folder `here`.
/// Strips quotes and spaces around it, expands `%NAME%` variables, accepts This PC and resolves
/// `.` and `..`. `None` when nothing was typed.
pub fn parse_typed(typed: &str, here: &Loc) -> Option<Loc> {
    let t = typed.trim().trim_matches('"').trim();
    if t.is_empty() {
        return None;
    }
    if t.eq_ignore_ascii_case("This PC") {
        return Some(Loc::ThisPc);
    }
    let expanded = expand_env(t).replace('/', "\\");
    let p = Path::new(&expanded);
    let full = if p.has_root() && matches!(p.components().next(), Some(Component::Prefix(_))) {
        p.to_path_buf()
    } else if let Some(Component::Prefix(x)) = p.components().next()
        && matches!(x.kind(), Prefix::Disk(_))
    {
        // `C:` or `C:name` counts from the root of that drive.
        let mut r = PathBuf::from(format!("{}\\", x.as_os_str().to_string_lossy()));
        r.extend(p.components().skip(1));
        r
    } else {
        match here {
            Loc::Dir(d) if p.has_root() => {
                // `\name` counts from the root of the open folder's drive.
                let mut r = PathBuf::new();
                r.extend(d.components().take_while(|c| matches!(c, Component::Prefix(_))));
                r.push(p);
                r
            }
            Loc::Dir(d) => d.join(p),
            Loc::ThisPc => return None,
        }
    };
    Some(Loc::Dir(normalise(&full)))
}

/// Resolves `.` and `..` without touching the disk, never going above the root.
pub fn normalise(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if out.parent().is_some() {
                    out.pop();
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn expand_env(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('%') {
            Some(j) if j > 0 => match std::env::var(&after[..j]) {
                Ok(v) => {
                    out.push_str(&v);
                    rest = &after[j + 1..];
                }
                Err(_) => {
                    out.push('%');
                    rest = after;
                }
            },
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Splits a name field's text into the folder part, typed before the last `\` or `/`, and the
/// name. The folder part is `None` for a bare name.
pub fn split_typed(typed: &str) -> (Option<String>, String) {
    let t = typed.trim().trim_matches('"').trim();
    match t.rfind(['\\', '/']) {
        Some(i) => (Some(t[..=i].to_owned()), t[i + 1..].to_owned()),
        None if t.len() >= 2 && t.as_bytes()[1] == b':' && t.as_bytes()[0].is_ascii_alphabetic() => {
            (Some(t[..2].to_owned()), t[2..].to_owned())
        }
        None => (None, t.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::fs::PlaceIcon;
    use super::*;

    #[test]
    fn names_follow_windows_rules() {
        assert_eq!(name_problem("Copper Sky"), None);
        assert_eq!(name_problem("  "), Some("Enter a name.".into()));
        for bad in ["a/b", "a\\b", "a:b", "a*b", "a?b", "a\"b", "a<b", "a>b", "a|b"] {
            assert!(name_problem(bad).unwrap().contains("characters"), "{bad}");
        }
        for reserved in ["CON", "con.rp360p", "PRN", "aux", "NUL.txt", "COM1", "lpt9.rp360b"] {
            assert!(name_problem(reserved).unwrap().contains("reserved"), "{reserved}");
        }
        for fine in ["CONSOLE", "COM0", "COM10", "Concert"] {
            assert_eq!(name_problem(fine), None, "{fine}");
        }
        assert!(name_problem("dot.").is_some());
        assert!(name_problem(&"x".repeat(256)).is_some());
    }

    #[test]
    fn extension_added_once() {
        assert_eq!(with_extension("Clean", "rp360p"), "Clean.rp360p");
        assert_eq!(with_extension("Clean.RP360P", "rp360p"), "Clean.RP360P");
        assert_eq!(with_extension("Clean.txt", "rp360p"), "Clean.txt.rp360p");
        assert_eq!(with_extension("x", ""), "x");
    }

    #[test]
    fn types_and_sizes() {
        assert_eq!(type_name("Gig", true), "File folder");
        assert_eq!(type_name("a.rp360p", false), "Stompdeck preset");
        assert_eq!(type_name("a.RP360B", false), "Stompdeck bank");
        assert_eq!(type_name("notes.txt", false), "TXT File");
        assert_eq!(type_name("README", false), "File");
        assert_eq!(size_text(1), "1 KB");
        assert_eq!(size_text(4096), "4 KB");
        assert_eq!(size_text(4097), "5 KB");
        assert_eq!(size_text(1_446_000), "1\u{202f}413 KB");
    }

    #[test]
    fn names_sort_by_number_value() {
        let mut v = vec!["take 10", "Take 2", "take 1", "apple", "Banana"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["apple", "Banana", "take 1", "Take 2", "take 10"]);
    }

    fn places() -> (Vec<Place>, Vec<Place>) {
        let known = vec![Place {
            label: "Documents".into(),
            path: PathBuf::from(r"C:\Users\you\Documents"),
            icon: PlaceIcon::Documents,
        }];
        let drives = vec![Place {
            label: "Local Disk (C:)".into(),
            path: PathBuf::from(r"C:\"),
            icon: PlaceIcon::Drive,
        }];
        (known, drives)
    }

    #[test]
    fn address_segments() {
        let (k, d) = places();
        let labels = |p: &str| -> Vec<String> {
            segments(&Loc::Dir(PathBuf::from(p)), &k, &d).into_iter().map(|s| s.0).collect()
        };
        assert_eq!(labels(r"C:\Users\you\Documents\Stompdeck"), ["This PC", "Documents", "Stompdeck"]);
        assert_eq!(labels(r"c:\users\you\documents"), ["This PC", "Documents"], "case ignored");
        assert_eq!(labels(r"C:\Temp\x"), ["This PC", "Local Disk (C:)", "Temp", "x"]);
        assert_eq!(labels(r"\\nas\music\Gigs"), [r"\\nas\music", "Gigs"]);
        let segs = segments(&Loc::Dir(PathBuf::from(r"C:\Temp\x")), &k, &d);
        assert_eq!(segs[2].1, Loc::Dir(PathBuf::from(r"C:\Temp")));
        assert_eq!(segs[1].1, Loc::Dir(PathBuf::from(r"C:\")));
        assert_eq!(segments(&Loc::ThisPc, &k, &d), vec![("This PC".into(), Loc::ThisPc)]);
    }

    #[test]
    fn up_goes_to_this_pc_from_a_drive() {
        let l = Loc::Dir(PathBuf::from(r"C:\Temp"));
        assert_eq!(l.up(), Some(Loc::Dir(PathBuf::from(r"C:\"))));
        assert_eq!(Loc::Dir(PathBuf::from(r"C:\")).up(), Some(Loc::ThisPc));
        assert_eq!(Loc::ThisPc.up(), None);
        assert_eq!(Loc::Dir(PathBuf::from(r"C:\")).name(), "C:");
    }

    #[test]
    fn typed_paths() {
        let here = Loc::Dir(PathBuf::from(r"C:\Users\you\Documents"));
        let p = |s: &str| parse_typed(s, &here);
        assert_eq!(p(r"D:\Gigs"), Some(Loc::Dir(PathBuf::from(r"D:\Gigs"))));
        assert_eq!(p(r#"  "D:\Gigs"  "#), Some(Loc::Dir(PathBuf::from(r"D:\Gigs"))));
        assert_eq!(p("Stompdeck"), Some(Loc::Dir(PathBuf::from(r"C:\Users\you\Documents\Stompdeck"))));
        assert_eq!(p(r"..\Music"), Some(Loc::Dir(PathBuf::from(r"C:\Users\you\Music"))));
        assert_eq!(p("D:"), Some(Loc::Dir(PathBuf::from(r"D:\"))));
        assert_eq!(p(r"\Temp"), Some(Loc::Dir(PathBuf::from(r"C:\Temp"))));
        assert_eq!(p(r"\\nas\music\Gigs"), Some(Loc::Dir(PathBuf::from(r"\\nas\music\Gigs"))));
        assert_eq!(p("this pc"), Some(Loc::ThisPc));
        assert_eq!(p("   "), None);
        // SAFETY: a variable only this test sets and reads.
        unsafe { std::env::set_var("STOMPDECK_TEST_DIR", r"E:\Shared") };
        assert_eq!(p(r"%STOMPDECK_TEST_DIR%\x"), Some(Loc::Dir(PathBuf::from(r"E:\Shared\x"))));
        assert_eq!(p("100%"), Some(Loc::Dir(PathBuf::from(r"C:\Users\you\Documents\100%"))));
    }

    #[test]
    fn typed_names_split() {
        assert_eq!(split_typed("Clean"), (None, "Clean".into()));
        assert_eq!(split_typed(r"Gigs\Clean"), (Some(r"Gigs\".into()), "Clean".into()));
        assert_eq!(split_typed(r"D:\x\Clean.rp360p"), (Some(r"D:\x\".into()), "Clean.rp360p".into()));
        assert_eq!(split_typed("D:Clean"), (Some("D:".into()), "Clean".into()));
    }
}
