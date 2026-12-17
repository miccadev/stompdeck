// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — tests of the app's file and folder choices
// Copyright (C) 2026 Micca Dev
//
// Checks that each file action opens the dialog with the right mode, filters, start folder and
// proposed name, and that the choice does what the action is for. Also checks that no text in
// the UI promises a later feature.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use eframe::egui;

use super::tests::{
    button_centre, click_at, drawn_texts, frames, headless, key_event, run_frame, settle_actions,
};
use super::write_paths_tests::unit;
use super::*;
use crate::file_dialog::fs::{MemFs, Place, PlaceIcon, Places};
use crate::file_dialog::names::Loc;
use crate::file_dialog::{
    ALL_FILES, BANK, FileDialog, Filter, Mode, Outcome, PRESET, Purpose, STOMPDECK_FILES,
};

const DOCS: &str = r"C:\Users\you\Documents";

fn home() -> PathBuf {
    Path::new(DOCS).join("Stompdeck")
}

/// A small in-memory disk. Documents holds the default folder with a Backups folder, a Gig
/// folder, a preset and a bank, and drive D has one more folder.
fn disk() -> Arc<MemFs> {
    let fs = MemFs::new();
    let h = home();
    fs.dir(h.join("Backups"))
        .dir(h.join("Gig"))
        .file(h.join("Fixture Tone.rp360p"), 3_900, (2025, 5, 16, 9, 15))
        .file(h.join(r"Backups\Saturday.rp360b"), 421_000, (2025, 5, 15, 21, 22))
        .dir(r"D:\Elsewhere");
    fs.set_places(Places {
        known: vec![Place {
            label: "Documents".into(),
            path: PathBuf::from(DOCS),
            icon: PlaceIcon::Documents,
        }],
        drives: vec![Place {
            label: "Data (D:)".into(),
            path: PathBuf::from(r"D:\"),
            icon: PlaceIcon::Drive,
        }],
    });
    Arc::new(fs)
}

/// Puts `app` on the `disk` above, with its default folder inside that disk's Documents.
fn on_disk(app: &mut EditorApp) -> Arc<MemFs> {
    let fs = disk();
    app.file_system = fs.clone();
    app.hooks.documents = Some(PathBuf::from(DOCS));
    app.lib.files_dir = home().join("Gig");
    fs
}

/// The open file dialog, once its listing has arrived.
fn open_dialog(app: &mut EditorApp) -> &mut FileDialog {
    let d = app.file_dialog.as_mut().expect("the file dialog is open");
    assert!(d.settle(Duration::from_secs(5)), "listing arrived");
    d
}

/// Purpose, mode, filter labels, start folder, proposed name, primary button.
type Case = (Purpose, Mode, Vec<&'static str>, PathBuf, String, &'static str);

fn labels(f: &[Filter]) -> Vec<&'static str> {
    f.iter().map(|f| f.label).collect()
}

/// Each action opens the dialog in its mode, with its filters, start folder and name.
#[test]
fn each_action_opens_its_dialog() {
    let (_ctx, mut app, _frame) = unit();
    on_disk(&mut app);
    let preset = super::file_choice::preset_file_name(&app.doc_name());
    let backup_name =
        PathBuf::from(app.default_backup_path()).file_name().unwrap().to_string_lossy().into_owned();
    let all = [STOMPDECK_FILES.label, PRESET.label, BANK.label, ALL_FILES.label];
    let cases: Vec<Case> = vec![
        (Purpose::OpenFile, Mode::Open, all.to_vec(), home(), String::new(), "Open"),
        (Purpose::OpenFolder, Mode::Folder, vec![], home().join("Gig"), String::new(), "Select folder"),
        (Purpose::SaveAs, Mode::Save, vec![PRESET.label], home(), preset.clone(), "Save"),
        (
            Purpose::Export(Source::User(2)),
            Mode::Save,
            vec![PRESET.label],
            home(),
            "Row three.rp360p".into(),
            "Save",
        ),
        (Purpose::Backup, Mode::Save, vec![BANK.label], home().join("Backups"), backup_name, "Save"),
        (
            Purpose::Restore,
            Mode::Open,
            vec![BANK.label, ALL_FILES.label],
            home().join("Backups"),
            String::new(),
            "Open",
        ),
        (Purpose::DefaultFolder, Mode::Folder, vec![], home(), String::new(), "Select folder"),
    ];
    for (purpose, mode, filters, start, name, primary) in cases {
        match &purpose {
            Purpose::Export(src) => app.ask_export(src.clone(), "Row three"),
            p => app.open_file_dialog(p.clone()),
        }
        let d = open_dialog(&mut app);
        assert_eq!(d.purpose, purpose);
        assert_eq!(d.mode(), mode, "{purpose:?}");
        assert_eq!(labels(d.filters()), filters, "{purpose:?}");
        assert_eq!(d.loc, Loc::Dir(start), "{purpose:?}");
        assert_eq!(d.name, name, "{purpose:?}");
        assert_eq!(d.purpose.primary(), primary, "{purpose:?}");
        assert!(d.error.is_none(), "{purpose:?}: {:?}", d.error);
        app.finish_file_dialog(Outcome::Cancelled);
        assert!(app.file_dialog.is_none());
    }
    // A missing start folder falls back to the default folder.
    app.lib.files_dir = PathBuf::from(r"E:\Unplugged");
    app.open_file_dialog(Purpose::OpenFolder);
    assert_eq!(open_dialog(&mut app).loc, Loc::Dir(home()));
}

/// The choice does what the action is for. Each action remembers its folder and window size, and
/// the sidebar lists the last five folders used, newest first.
#[test]
fn choices_act_and_are_remembered() {
    let (_ctx, mut app, _frame) = headless();
    let fs = on_disk(&mut app);
    // Open folder shows the chosen folder on the Files tab.
    app.open_file_dialog(Purpose::OpenFolder);
    let d = open_dialog(&mut app);
    d.navigate(Loc::Dir(PathBuf::from(r"D:\Elsewhere")));
    d.settle(Duration::from_secs(5));
    d.size = [1000.0, 640.0];
    d.commit();
    let o = d.result.take().unwrap();
    app.finish_file_dialog(o);
    assert_eq!((&app.lib.files_dir, app.lib.tab), (&PathBuf::from(r"D:\Elsewhere"), LibTab::Files));
    assert_eq!(app.recent_folders, [PathBuf::from(r"D:\Elsewhere")]);
    let place = &app.dialog_places["open-folder"];
    assert_eq!((place.dir.as_deref(), place.size), (Some(r"D:\Elsewhere"), Some([1000.0, 640.0])));
    // Opened again, the dialog keeps its size and lists the folder as recent.
    app.open_file_dialog(Purpose::OpenFolder);
    assert_eq!(open_dialog(&mut app).size, [1000.0, 640.0]);
    assert_eq!(open_dialog(&mut app).recent, [PathBuf::from(r"D:\Elsewhere")]);
    app.finish_file_dialog(Outcome::Cancelled);
    app.open_file_dialog(Purpose::OpenFile);
    let d = open_dialog(&mut app);
    d.activate("Gig");
    d.settle(Duration::from_secs(5));
    d.cancel();
    let o = d.result.take().unwrap();
    app.finish_file_dialog(o);
    assert!(app.dialog_places["open"].dir.is_none(), "a cancelled dialog keeps no folder");
    // The recent list holds five folders at most, newest first, each only once.
    for (i, f) in ["a", "b", "c", "d", "e", "f", "c"].iter().enumerate() {
        let dir = PathBuf::from(format!(r"D:\{f}"));
        fs.dir(&dir);
        app.open_file_dialog(Purpose::DefaultFolder);
        let d = open_dialog(&mut app);
        d.navigate(Loc::Dir(dir.clone()));
        assert!(d.settle(Duration::from_secs(5)), "{i}");
        d.commit();
        let o = d.result.take().unwrap();
        app.finish_file_dialog(o);
    }
    let recent: Vec<String> = app.recent_folders.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    assert_eq!(recent, [r"D:\c", r"D:\f", r"D:\e", r"D:\d", r"D:\b"]);
    // The chosen default folder takes effect at once, on the Files tab too.
    assert_eq!(app.default_folder(), PathBuf::from(r"D:\c"));
    assert_eq!(app.lib.files_dir, PathBuf::from(r"D:\c"));
    // Choosing an existing file as the backup destination means replacing it. The dialog has
    // already asked.
    app.dialog = Some(Dialog::Backup { path: app.default_backup_path(), started: false });
    app.backup_replaces = None;
    app.finish_file_dialog(Outcome::Cancelled);
    app.file_dialog = Some(FileDialog::new(
        Purpose::Backup,
        fs.clone(),
        crate::file_dialog::state::Opening { start: home().join("Backups"), ..Default::default() },
    ));
    let saturday = home().join(r"Backups\Saturday.rp360b");
    app.finish_file_dialog(Outcome::Picked(saturday.clone()));
    let p = saturday.to_string_lossy().into_owned();
    assert!(matches!(&app.dialog, Some(Dialog::Backup { path, .. }) if *path == p), "{:?}", app.dialog);
    // The file exists on the dialog's disk, so it is replaced. The dialog asked before it
    // returned the choice.
    assert_eq!(app.backup_replaces.as_deref(), Some(p.as_str()));
    // A new name replaces nothing.
    let sunday = home().join(r"Backups\Sunday.rp360b");
    app.file_dialog = Some(FileDialog::new(
        Purpose::Backup,
        fs.clone(),
        crate::file_dialog::state::Opening { start: home().join("Backups"), ..Default::default() },
    ));
    app.finish_file_dialog(Outcome::Picked(sunday));
    assert_eq!(app.backup_replaces, None);
    // The settings file keeps every dialog's folder and size.
    let saved = crate::settings::Settings { file_dialogs: app.dialog_places.clone(), ..Default::default() };
    let back: crate::settings::Settings =
        serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
    assert_eq!(back.file_dialogs, app.dialog_places);
}

/// Ctrl+O and the Change and Browse buttons in Settings, Backup and Restore open the dialog. While
/// it is open it takes the keyboard, so Esc closes only the file dialog and the app's shortcuts do
/// nothing.
#[test]
fn opened_from_the_ui_and_above_everything() {
    let (ctx, mut app, mut frame) = unit();
    on_disk(&mut app);
    run_frame(&ctx, &mut app, &mut frame, vec![key_event(egui::Key::O, egui::Modifiers::COMMAND)]);
    assert_eq!(app.file_dialog.as_ref().map(|d| d.purpose.clone()), Some(Purpose::OpenFile));
    // Ctrl+S does nothing behind the dialog.
    run_frame(&ctx, &mut app, &mut frame, vec![key_event(egui::Key::S, egui::Modifiers::COMMAND)]);
    assert!(app.dialog.is_none(), "{:?}", app.dialog);
    run_frame(&ctx, &mut app, &mut frame, vec![key_event(egui::Key::Escape, egui::Modifiers::NONE)]);
    assert!(app.file_dialog.is_none(), "Esc closes it");

    // The Change button of the default folder setting.
    app.settings_open = true;
    let out = frames(&ctx, &mut app, &mut frame, 10);
    let at = button_centre(&out, "Change\u{2026}").expect("Change… button");
    click_at(&ctx, &mut app, &mut frame, at);
    assert_eq!(app.file_dialog.as_ref().map(|d| d.mode()), Some(Mode::Folder));
    run_frame(&ctx, &mut app, &mut frame, vec![key_event(egui::Key::Escape, egui::Modifiers::NONE)]);
    assert!(app.file_dialog.is_none() && app.settings_open, "Esc closed the file dialog only");
    app.settings_open = false;

    // Browse in Backup all opens above the Backup dialog, which stays open after Esc.
    app.dialog = Some(Dialog::Backup { path: app.default_backup_path(), started: false });
    let out = frames(&ctx, &mut app, &mut frame, 20);
    let at = button_centre(&out, "Browse\u{2026}").expect("Browse… button");
    click_at(&ctx, &mut app, &mut frame, at);
    assert_eq!(app.file_dialog.as_ref().map(|d| d.purpose.clone()), Some(Purpose::Backup));
    let texts = drawn_texts(&frames(&ctx, &mut app, &mut frame, 5));
    assert!(texts.iter().any(|t| t == "Save backup as"), "{texts:?}");
    run_frame(&ctx, &mut app, &mut frame, vec![key_event(egui::Key::Escape, egui::Modifiers::NONE)]);
    assert!(app.file_dialog.is_none());
    assert!(matches!(app.dialog, Some(Dialog::Backup { .. })), "{:?}", app.dialog);
    app.dialog = None;

    // Restore all with no file chosen opens the dialog at once, and Browse opens it again.
    app.ask_restore();
    assert_eq!(app.file_dialog.as_ref().map(|d| d.purpose.clone()), Some(Purpose::Restore));
    app.finish_file_dialog(Outcome::Cancelled);
    let out = frames(&ctx, &mut app, &mut frame, 20);
    let at = button_centre(&out, "Browse\u{2026}").expect("Browse… button of Restore");
    click_at(&ctx, &mut app, &mut frame, at);
    assert_eq!(app.file_dialog.as_ref().map(|d| d.purpose.clone()), Some(Purpose::Restore));
    settle_actions(&mut app);
}

/// Each of the three modes draws its title, sidebar, columns, footer and buttons. Save asks before
/// it replaces an existing file.
#[test]
fn the_three_modes_draw_their_parts() {
    let (ctx, mut app, mut frame) = unit();
    on_disk(&mut app);
    for (purpose, title, field, primary) in [
        (Purpose::OpenFile, "Open preset or bank", "File name", "Open"),
        (Purpose::SaveAs, "Save preset as", "File name", "Save"),
        (Purpose::DefaultFolder, "Choose default folder", "Folder", "Select folder"),
    ] {
        app.open_file_dialog(purpose.clone());
        open_dialog(&mut app);
        let out = frames(&ctx, &mut app, &mut frame, 10);
        let texts = drawn_texts(&out);
        for t in [
            title,
            field,
            "QUICK ACCESS",
            "THIS PC",
            "Documents",
            "Data (D:)",
            "Name",
            "Date modified",
            "Type",
            "Size",
            "Gig",
        ] {
            assert!(texts.iter().any(|x| x == t), "{purpose:?}: no {t:?} in {texts:?}");
        }
        assert_eq!(texts.iter().any(|x| x == "New folder"), purpose != Purpose::OpenFile, "{purpose:?}");
        for b in ["Cancel", primary] {
            assert!(button_centre(&out, b).is_some(), "{purpose:?}: no {b} button");
        }
        assert_eq!(app.file_dialog.as_ref().unwrap().size, [880.0, 580.0]);
        if purpose == Purpose::SaveAs {
            let d = app.file_dialog.as_mut().unwrap();
            d.name = "Fixture Tone".into();
            d.commit();
            let out = frames(&ctx, &mut app, &mut frame, 5);
            let texts = drawn_texts(&out);
            assert!(texts.iter().any(|t| t == "Replace \u{201c}Fixture Tone.rp360p\u{201d}?"), "{texts:?}");
            let at = button_centre(&out, "Replace").expect("Replace button");
            click_at(&ctx, &mut app, &mut frame, at);
            settle_actions(&mut app);
            assert!(app.file_dialog.is_none(), "replaced: the dialog closed");
        } else {
            app.finish_file_dialog(Outcome::Cancelled);
        }
    }
}

/// No text promises a later feature, neither a string literal outside the tests nor anything
/// Settings draws.
#[test]
fn no_placeholder_text() {
    let banned = ["coming later", "(later)", "soon"];
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![src.clone()];
    let mut hits = Vec::new();
    while let Some(p) = files.pop() {
        if p.is_dir() {
            files.extend(std::fs::read_dir(&p).unwrap().flatten().map(|e| e.path()));
            continue;
        }
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        // Skip test modules and anything in a `tests` folder.
        let test_file = name.ends_with("tests.rs")
            || p.strip_prefix(&src).unwrap().components().any(|c| c.as_os_str() == "tests");
        if !name.ends_with(".rs") || test_file {
            continue;
        }
        let text = std::fs::read_to_string(&p).unwrap();
        // Unit tests inside a file come at its end.
        let code = text.split("#[cfg(test)]\nmod tests").next().unwrap();
        for (n, line) in code.lines().enumerate() {
            if line.trim_start().starts_with("//") {
                continue;
            }
            for lit in line.split('"').skip(1).step_by(2) {
                let l = lit.to_lowercase();
                if banned.iter().any(|b| l.contains(b)) {
                    hits.push(format!("{name}:{}: {lit}", n + 1));
                }
            }
        }
    }
    assert!(hits.is_empty(), "{hits:#?}");
    let (ctx, mut app, mut frame) = headless();
    app.settings_open = true;
    let texts = drawn_texts(&frames(&ctx, &mut app, &mut frame, 5));
    assert!(!texts.iter().any(|t| banned.iter().any(|b| t.to_lowercase().contains(b))), "{texts:?}");
}
