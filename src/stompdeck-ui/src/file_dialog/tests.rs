// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — tests of the file dialog
// Copyright (C) 2026 Micca Dev
//
// Tests of the dialog on a file system held in memory, including a slow drive that must not
// block.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::fs::{FileSystem, MemFs, Place, PlaceIcon, Places};
use super::names::Loc;
use super::state::{Column, FileDialog, Focus, Key, Opening};
use super::{Mode, Outcome, Purpose};

const HOME: &str = r"C:\Users\you";

fn sd() -> PathBuf {
    PathBuf::from(HOME).join(r"Documents\Stompdeck")
}

/// A disk with a typical Stompdeck folder of presets, banks, subfolders, a hidden file and a
/// shortcut to a folder on D:. It also has an unreadable folder and a network share.
fn disk() -> Arc<MemFs> {
    let fs = MemFs::new();
    let d = sd();
    fs.dir_at(d.join("Backups"), (2025, 5, 17, 10, 12))
        .dir_at(d.join("Gig 2025"), (2025, 4, 2, 19, 40))
        .dir_at(d.join("Acoustic set"), (2025, 3, 28, 21, 5))
        .file(d.join("user-bank-2025-05-15.rp360b"), 421_000, (2025, 5, 15, 21, 22))
        .file(d.join("user-bank-2025-05-16.rp360b"), 421_000, (2025, 5, 16, 18, 3))
        .file(d.join("Attic Echo.rp360p"), 3_900, (2025, 5, 16, 22, 41))
        .file(d.join("Copper Sky.rp360p"), 4_100, (2025, 5, 16, 9, 15))
        .file(d.join("Porch Light.rp360p"), 3_800, (2025, 5, 16, 14, 52))
        .file(d.join("Slow River.rp360p"), 3_700, (2025, 5, 15, 20, 30))
        .file(d.join("notes.txt"), 10, (2025, 1, 1, 0, 0))
        .hidden_file(d.join("desktop.ini"))
        .link(d.join("Gigs on D.lnk"), r"D:\Gigs")
        .dir(r"D:\Gigs\Spring")
        .file(d.join(r"Gig 2025\Set 1.rp360p"), 3_000, (2025, 4, 1, 20, 0))
        .file(d.join(r"Backups\old.rp360b"), 421_000, (2025, 3, 1, 8, 0))
        .unreadable(r"C:\System Volume Information", "No access to “C:\\System Volume Information”.")
        .dir(r"\\nas\music\Gigs")
        .dir(PathBuf::from(HOME).join("Documents").join("Stage"));
    fs.set_places(Places {
        known: vec![Place {
            label: "Documents".into(),
            path: PathBuf::from(HOME).join("Documents"),
            icon: PlaceIcon::Documents,
        }],
        drives: vec![
            Place { label: "Local Disk (C:)".into(), path: PathBuf::from(r"C:\"), icon: PlaceIcon::Drive },
            Place { label: "Data (D:)".into(), path: PathBuf::from(r"D:\"), icon: PlaceIcon::Drive },
        ],
    });
    Arc::new(fs)
}

fn open_at(purpose: Purpose, fs: Arc<MemFs>, start: PathBuf, name: &str) -> FileDialog {
    let o = Opening { start, name: name.into(), default_folder: sd(), ..Default::default() };
    let mut d = FileDialog::new(purpose, fs, o);
    assert!(d.settle(Duration::from_secs(5)), "listing arrived");
    d
}

fn open(purpose: Purpose) -> (FileDialog, Arc<MemFs>) {
    let fs = disk();
    (open_at(purpose, fs.clone(), sd(), ""), fs)
}

fn names(d: &FileDialog) -> Vec<String> {
    d.rows().into_iter().map(|e| e.name.clone()).collect()
}

fn settle(d: &mut FileDialog) {
    assert!(d.settle(Duration::from_secs(5)), "settled");
}

fn here(d: &FileDialog) -> PathBuf {
    d.loc.dir().expect("a folder").to_path_buf()
}

#[test]
fn back_forward_up_and_segments() {
    let (mut d, _) = open(Purpose::OpenFile);
    assert!(!d.can_back() && !d.can_forward() && d.can_up());
    d.activate("Gig 2025");
    settle(&mut d);
    assert_eq!(here(&d), sd().join("Gig 2025"));
    assert_eq!(names(&d), ["Set 1.rp360p"]);
    d.back();
    settle(&mut d);
    assert_eq!(here(&d), sd());
    assert!(d.can_forward());
    d.forward();
    settle(&mut d);
    assert_eq!(here(&d), sd().join("Gig 2025"));
    // Up selects the folder it came from.
    d.up();
    settle(&mut d);
    assert_eq!((here(&d), d.selected.as_deref()), (sd(), Some("Gig 2025")));
    // The address bar's segments.
    let segs = super::names::segments(&d.loc, &d.known, &d.drives);
    let labels: Vec<&str> = segs.iter().map(|s| s.0.as_str()).collect();
    assert_eq!(labels, ["This PC", "Documents", "Stompdeck"]);
    d.navigate(segs[1].1.clone());
    settle(&mut d);
    assert_eq!(here(&d), PathBuf::from(HOME).join("Documents"));
    // Up from a drive root leads to This PC with the drives.
    d.navigate(Loc::Dir(PathBuf::from(r"C:\")));
    settle(&mut d);
    d.up();
    settle(&mut d);
    assert_eq!(d.loc, Loc::ThisPc);
    assert_eq!(names(&d), ["Data (D:)", "Local Disk (C:)"]);
    assert!(!d.can_up());
}

#[test]
fn typed_paths_unc_and_files() {
    let (mut d, _) = open(Purpose::OpenFile);
    d.key(Key::CtrlL, 0.0);
    assert_eq!(d.address.as_deref(), Some(sd().to_string_lossy().as_ref()), "Ctrl+L: the path to edit");
    d.address = Some(r"\\nas\music\Gigs".into());
    d.key(Key::Enter, 0.0);
    settle(&mut d);
    assert_eq!(here(&d), PathBuf::from(r"\\nas\music\Gigs"), "a typed network path");
    assert_eq!(d.address, None);
    // For a folder that is not there, the open folder stays and the amber line says why.
    d.key(Key::F4, 0.0);
    d.address = Some(r"C:\No\Such\Folder".into());
    d.key(Key::Enter, 0.0);
    settle(&mut d);
    assert_eq!(here(&d), PathBuf::from(r"\\nas\music\Gigs"));
    assert!(d.error.as_deref().unwrap().contains("Can't find"), "{:?}", d.error);
    assert!(d.address.is_some(), "still editing");
    d.key(Key::Esc, 0.0);
    assert_eq!(d.address, None, "Esc returns to the segments");
    // Open picks a typed file.
    d.edit_address();
    d.address = Some(sd().join("Copper Sky.rp360p").to_string_lossy().into_owned());
    d.submit_address();
    settle(&mut d);
    assert_eq!(d.result, Some(Outcome::Picked(sd().join("Copper Sky.rp360p"))));
}

#[test]
fn tab_completes_folder_names() {
    let (mut d, _) = open(Purpose::OpenFile);
    d.edit_address();
    let docs = PathBuf::from(HOME).join("Documents");
    d.address = Some(format!(r"{}\st", docs.display()));
    d.key(Key::Tab, 0.0);
    settle(&mut d);
    assert_eq!(d.address, Some(format!(r"{}\Stage", docs.display())), "first match, case ignored");
    d.key(Key::Tab, 0.0);
    assert_eq!(d.address, Some(format!(r"{}\Stompdeck", docs.display())), "Tab again: the next");
    d.key(Key::Tab, 0.0);
    assert_eq!(d.address, Some(format!(r"{}\Stage", docs.display())), "and round again");
    // A name relative to the open folder.
    d.address = Some("Gi".into());
    d.key(Key::Tab, 0.0);
    settle(&mut d);
    assert_eq!(d.address.as_deref(), Some("Gig 2025"));
}

#[test]
fn sorting_keeps_folders_first() {
    let (mut d, _) = open(Purpose::OpenFile);
    d.filter = 3; // All files
    assert_eq!(
        names(&d),
        [
            "Acoustic set",
            "Backups",
            "Gig 2025",
            "Gigs on D",
            "Attic Echo.rp360p",
            "Copper Sky.rp360p",
            "notes.txt",
            "Porch Light.rp360p",
            "Slow River.rp360p",
            "user-bank-2025-05-15.rp360b",
            "user-bank-2025-05-16.rp360b",
        ]
    );
    d.sort_by(Column::Name);
    let n = names(&d);
    assert_eq!(&n[..4], ["Gigs on D", "Gig 2025", "Backups", "Acoustic set"], "descending, folders first");
    assert_eq!(n.last().map(String::as_str), Some("Attic Echo.rp360p"));
    d.sort_by(Column::Size);
    let n = names(&d);
    assert_eq!(n[4], "notes.txt", "smallest file after the folders");
    assert!(n[9].starts_with("user-bank") && n[10].starts_with("user-bank"));
    d.sort_by(Column::Modified);
    let n = names(&d);
    assert_eq!(n[4], "notes.txt", "oldest file first");
    assert_eq!(n[10], "Attic Echo.rp360p", "newest last");
    d.sort_by(Column::Modified);
    assert!(!d.ascending);
    assert_eq!(names(&d)[4], "Attic Echo.rp360p");
    d.sort_by(Column::Type);
    assert!(d.ascending);
    let n = names(&d);
    assert_eq!(n[4], "user-bank-2025-05-15.rp360b", "Stompdeck bank < Stompdeck preset < TXT File");
    assert_eq!(n[6], "Attic Echo.rp360p", "the same type: by name");
    assert_eq!(n[10], "notes.txt");
}

#[test]
fn filters_hidden_files_shortcuts_and_search() {
    let (mut d, _) = open(Purpose::OpenFile);
    assert_eq!(d.filters()[0].label, "Stompdeck files (*.rp360p; *.rp360b)");
    let all = names(&d);
    assert!(!all.contains(&"notes.txt".to_owned()) && !all.contains(&"desktop.ini".to_owned()));
    assert_eq!(all.iter().filter(|n| n.ends_with(".rp360p")).count(), 4);
    assert_eq!(all.iter().filter(|n| n.ends_with(".rp360b")).count(), 2);
    d.filter = 1;
    assert!(names(&d).iter().filter(|n| n.contains('.')).all(|n| n.ends_with(".rp360p")));
    d.filter = 2;
    assert!(names(&d).iter().filter(|n| n.contains('.')).all(|n| n.ends_with(".rp360b")));
    d.filter = 3;
    let n = names(&d);
    assert!(n.contains(&"notes.txt".to_owned()));
    assert!(!n.contains(&"desktop.ini".to_owned()), "hidden files never shown");
    // The shortcut is a folder named without .lnk, leading to its target.
    let lnk = d.rows().into_iter().find(|e| e.name == "Gigs on D").cloned().expect("shortcut");
    assert!(lnk.is_dir && lnk.link);
    assert_eq!(super::names::type_name(&lnk.name, lnk.is_dir), "File folder");
    d.activate("Gigs on D");
    settle(&mut d);
    assert_eq!(here(&d), PathBuf::from(r"D:\Gigs"));
    assert_eq!(names(&d), ["Spring"]);
    d.back();
    settle(&mut d);
    // Search matches part of a name, ignoring case and including folders. Esc clears it.
    d.key(Key::CtrlF, 0.0);
    assert_eq!(d.focus_request, Some(Focus::Search));
    d.focus = Focus::Search;
    d.search = "COPPER".into();
    assert_eq!(names(&d), ["Copper Sky.rp360p"]);
    d.search = "gig".into();
    assert_eq!(names(&d), ["Gig 2025", "Gigs on D"]);
    d.key(Key::Esc, 0.0);
    assert!(d.search.is_empty() && d.result.is_none(), "Esc clears the search first");
}

#[test]
fn keyboard_set() {
    let (mut d, fs) = open(Purpose::OpenFile);
    d.focus = Focus::List;
    d.key(Key::Down, 0.0);
    assert_eq!(d.selected.as_deref(), Some("Acoustic set"));
    d.key(Key::End, 0.0);
    assert_eq!(d.selected.as_deref(), Some("user-bank-2025-05-16.rp360b"));
    assert_eq!(d.name, "user-bank-2025-05-16.rp360b", "a file's name goes into the field");
    d.key(Key::Up, 0.0);
    assert_eq!(d.selected.as_deref(), Some("user-bank-2025-05-15.rp360b"));
    d.key(Key::Home, 0.0);
    assert_eq!(d.selected.as_deref(), Some("Acoustic set"));
    d.key(Key::PageDown, 0.0);
    assert_eq!(d.selected.as_deref(), Some("user-bank-2025-05-16.rp360b"), "a page down, at most to the end");
    // Letters typed quickly jump to a name. After a pause the type-ahead starts again.
    d.key(Key::Char('p'), 10.0);
    d.key(Key::Char('l'), 10.2);
    assert_eq!(d.selected.as_deref(), Some("Porch Light.rp360p"));
    d.key(Key::Char('g'), 12.0);
    assert_eq!(d.selected.as_deref(), Some("Gig 2025"));
    d.key(Key::Char('g'), 12.1);
    assert_eq!(d.selected.as_deref(), Some("Gigs on D"), "the same letter again: the next");
    // Delete deletes nothing.
    let before = fs.list(&sd()).unwrap().len();
    d.key(Key::Delete, 13.0);
    assert_eq!(fs.list(&sd()).unwrap().len(), before);
    // Enter on a folder opens it, Backspace goes up, and Alt with the arrow keys moves through
    // the history.
    d.select("Gig 2025");
    d.key(Key::Enter, 14.0);
    settle(&mut d);
    assert_eq!(here(&d), sd().join("Gig 2025"));
    d.key(Key::Backspace, 15.0);
    settle(&mut d);
    assert_eq!(here(&d), sd());
    d.key(Key::AltLeft, 16.0);
    settle(&mut d);
    assert_eq!(here(&d), sd().join("Gig 2025"));
    d.key(Key::AltRight, 17.0);
    settle(&mut d);
    assert_eq!(here(&d), sd());
    d.key(Key::AltUp, 18.0);
    settle(&mut d);
    assert_eq!(here(&d), PathBuf::from(HOME).join("Documents"));
    // Enter on a file runs the primary action.
    d.navigate(Loc::Dir(sd()));
    settle(&mut d);
    d.select("Slow River.rp360p");
    d.key(Key::Enter, 19.0);
    assert_eq!(d.result, Some(Outcome::Picked(sd().join("Slow River.rp360p"))));
    // Open has no New folder, and Esc cancels.
    let (mut d, fs) = open(Purpose::OpenFile);
    d.key(Key::CtrlShiftN, 0.0);
    assert!(d.rename.is_none() && !fs.is_dir(&sd().join("New folder")));
    d.key(Key::Esc, 0.0);
    assert_eq!(d.result, Some(Outcome::Cancelled));
}

#[test]
fn save_rules() {
    let (mut d, fs) = open(Purpose::SaveAs);
    assert_eq!(d.mode(), Mode::Save);
    assert_eq!(d.focus, Focus::Name, "the name field has the keys");
    // The extension is added.
    d.name = "New Sound".into();
    d.commit();
    assert_eq!(d.result, Some(Outcome::Picked(sd().join("New Sound.rp360p"))));
    // Invalid characters and reserved names are refused under the field.
    for bad in ["a*b", "x\"y", "what?", "x|y", "<x>", "CON", "lpt1.rp360p"] {
        let (mut d, _) = open(Purpose::SaveAs);
        d.name = bad.into();
        d.commit();
        assert!(d.result.is_none() && d.name_error.is_some(), "{bad}: {:?}", d.result);
    }
    // With a blank name, Save is not available and does nothing.
    let (mut d, _) = open(Purpose::SaveAs);
    d.name = "   ".into();
    assert!(!d.can_commit());
    d.commit();
    assert!(d.result.is_none());
    // An existing file raises the Replace question. Cancel keeps the dialog and Replace picks it.
    let (mut d, _) = open(Purpose::SaveAs);
    d.name = "Copper Sky".into();
    d.commit();
    assert_eq!(d.replace, Some(sd().join("Copper Sky.rp360p")));
    assert!(d.result.is_none());
    d.key(Key::Esc, 0.0);
    assert!(d.replace.is_none() && d.result.is_none(), "Cancel: back to the name");
    d.commit();
    d.answer_replace(true);
    assert_eq!(d.result, Some(Outcome::Picked(sd().join("Copper Sky.rp360p"))));
    // A folder's name opens the folder. A name in a missing folder is refused and nothing is
    // made.
    let (mut d, _) = open(Purpose::SaveAs);
    d.name = "Gig 2025".into();
    d.commit();
    settle(&mut d);
    assert_eq!((here(&d), d.result.clone()), (sd().join("Gig 2025"), None));
    d.name = r"..\Missing\x".into();
    d.commit();
    settle(&mut d);
    assert!(d.name_error.as_deref().unwrap().contains("does not exist"), "{:?}", d.name_error);
    assert!(!fs.is_dir(&sd().join("Missing")), "no folder made");
    // A name with an existing folder in front is saved there.
    d.name = r"..\Backups\Typed".into();
    d.commit();
    settle(&mut d);
    assert_eq!(d.result, Some(Outcome::Picked(sd().join(r"Backups\Typed.rp360p"))));
    // Backup adds the bank extension.
    let (mut d, _) = open(Purpose::Backup);
    d.name = "Saturday".into();
    d.commit();
    assert_eq!(d.result, Some(Outcome::Picked(sd().join("Saturday.rp360b"))));
}

#[test]
fn new_folder_and_rename() {
    let (mut d, fs) = open(Purpose::SaveAs);
    d.key(Key::CtrlShiftN, 0.0);
    let r = d.rename.clone().expect("a new row in rename state");
    assert_eq!((r.from, r.text.as_str()), (None, "New folder"));
    assert!(!fs.is_dir(&sd().join("New folder")), "made only when the name is confirmed");
    d.rename.as_mut().unwrap().text = "Covers".into();
    d.key(Key::Enter, 0.0);
    settle(&mut d);
    assert!(fs.is_dir(&sd().join("Covers")));
    assert_eq!(d.selected.as_deref(), Some("Covers"));
    // Esc on a new row makes nothing.
    d.new_folder();
    d.key(Key::Esc, 0.0);
    assert!(d.rename.is_none() && !fs.is_dir(&sd().join("New folder")));
    // The next free name.
    fs.dir(sd().join("New folder"));
    d.navigate(Loc::Dir(sd()));
    settle(&mut d);
    d.new_folder();
    assert_eq!(d.rename.as_ref().map(|r| r.text.as_str()), Some("New folder (2)"));
    d.cancel_rename();
    // F2 renames the selected file. A bad name is refused and nothing changes.
    d.focus = Focus::List;
    d.select("Slow River.rp360p");
    d.key(Key::F2, 0.0);
    assert_eq!(d.rename.as_ref().and_then(|r| r.from.as_deref()), Some("Slow River.rp360p"));
    d.rename.as_mut().unwrap().text = "Slow:River.rp360p".into();
    d.commit_rename();
    assert!(d.error.is_some() && fs.is_file(&sd().join("Slow River.rp360p")));
    d.rename.as_mut().unwrap().text = "Slow Rain.rp360p".into();
    d.commit_rename();
    settle(&mut d);
    assert!(fs.is_file(&sd().join("Slow Rain.rp360p")) && !fs.is_file(&sd().join("Slow River.rp360p")));
    assert_eq!(d.selected.as_deref(), Some("Slow Rain.rp360p"));
    // Shortcuts are not renamed, as their target would be.
    d.select("Gigs on D");
    d.focus = Focus::List;
    d.key(Key::F2, 0.0);
    assert!(d.rename.is_none());
}

#[test]
fn folder_mode_picks_folders() {
    let (mut d, _) = open(Purpose::DefaultFolder);
    assert_eq!((d.mode(), d.purpose.primary()), (Mode::Folder, "Select folder"));
    // Files are listed but cannot be selected.
    assert!(names(&d).contains(&"notes.txt".to_owned()));
    d.select("Copper Sky.rp360p");
    assert_eq!(d.selected, None);
    assert_eq!(d.folder_choice(), Some(sd()), "nothing selected: the open folder");
    d.focus = Focus::List;
    d.key(Key::End, 0.0);
    assert_eq!(d.selected.as_deref(), Some("Gigs on D"), "the keys move over folders only");
    d.select("Gig 2025");
    d.commit();
    assert_eq!(d.result, Some(Outcome::Picked(sd().join("Gig 2025"))));
}

#[test]
fn unreadable_folder_shows_the_amber_line() {
    let (mut d, _) = open(Purpose::OpenFile);
    d.navigate(Loc::Dir(PathBuf::from(r"C:\System Volume Information")));
    settle(&mut d);
    assert_eq!(here(&d), PathBuf::from(r"C:\System Volume Information"));
    assert!(d.error.as_deref().unwrap().starts_with("No access"));
    assert!(d.rows().is_empty());
    d.back();
    settle(&mut d);
    assert!(d.error.is_none() && !d.rows().is_empty());
    // A start folder that is gone falls back to `fallback`.
    let fs = disk();
    let o = Opening {
        start: PathBuf::from(r"C:\Gone"),
        fallback: Some(sd()),
        default_folder: sd(),
        ..Default::default()
    };
    let mut d = FileDialog::new(Purpose::OpenFile, fs, o);
    settle(&mut d);
    assert_eq!((here(&d), d.error.clone()), (sd(), None));
    assert!(!d.can_back(), "the fallback is not a step back");
}

#[test]
fn a_slow_drive_never_blocks() {
    let fs = disk();
    fs.slow(r"\\nas\music\Gigs");
    let mut d = open_at(Purpose::OpenFile, fs.clone(), sd(), "");
    let t = Instant::now();
    d.navigate(Loc::Dir(PathBuf::from(r"\\nas\music\Gigs")));
    for _ in 0..20 {
        d.poll();
        d.key(Key::Down, 0.0);
    }
    assert!(t.elapsed() < Duration::from_millis(2500), "the UI thread waited {:?}", t.elapsed());
    assert!(d.loading_for().is_some() && d.busy());
    assert_eq!(here(&d), sd(), "still showing the folder it was in");
    assert!(!names(&d).is_empty());
    fs.open_gate();
    settle(&mut d);
    assert_eq!(here(&d), PathBuf::from(r"\\nas\music\Gigs"));
    assert!(d.loading_for().is_none());
}

#[test]
fn window_size_never_below_the_minimum() {
    let o = Opening { start: sd(), size: Some([300.0, 900.0]), ..Default::default() };
    let d = FileDialog::new(Purpose::OpenFile, disk(), o);
    assert_eq!(d.size, [720.0, 900.0]);
    let d = FileDialog::new(Purpose::OpenFile, disk(), Opening { start: sd(), ..Default::default() });
    assert_eq!(d.size, [880.0, 580.0]);
}
