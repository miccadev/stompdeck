// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — tests of the actions that write to the unit and of switching presets
// Copyright (C) 2026 Micca Dev
//
// Runs the editor headless on the offline mock port. Writes run at once, with no dialog but their
// own confirmation. Switching presets and closing the app never ask, and edits of file presets
// stay in memory until Save. Save, Export and Backup start in the default folder, never in the
// working directory, and Settings shows exactly its rows.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui;

use super::tests::{
    Ui3, button_centre, clear_sky, click_at, drawn_texts, frames, headless, headless_unit, key_event, queued,
    run_frame, settle_actions, temp_dir, unit_preset,
};
use super::*;
use crate::file_dialog::fs::FileSystem;
use crate::file_dialog::real::RealFs;
use crate::file_dialog::{Outcome, Purpose};
use crate::folders::SaveKind;
use crate::widgets::global_slider::Mode;

/// The editor connected on the mock port, with the unit's edit buffer open and nothing queued.
pub(super) fn unit() -> Ui3 {
    let (ctx, mut app, frame) = headless_unit();
    ctx.enable_accesskit();
    // The mock port has no handshake, so mark the unit as connected and ready.
    app.preview.unit = true;
    app.client.as_mut().unwrap().clear_queue();
    (ctx, app, frame)
}

/// Clicks the button labelled `label` where the dialog draws it and returns the window commands
/// that follow.
pub(super) fn press(
    ctx: &egui::Context,
    app: &mut EditorApp,
    frame: &mut eframe::Frame,
    label: &str,
) -> Vec<egui::ViewportCommand> {
    let out = frames(ctx, app, frame, 20);
    let at = button_centre(&out, label).unwrap_or_else(|| panic!("no {label:?} button in {:?}", app.dialog));
    let mut cmds = commands(&click_at(ctx, app, frame, at));
    for _ in 0..3 {
        cmds.extend(commands(&run_frame(ctx, app, frame, vec![])));
    }
    cmds
}

fn commands(out: &egui::FullOutput) -> Vec<egui::ViewportCommand> {
    out.viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.commands.clone()).unwrap_or_default()
}

/// Runs one frame in which the window is asked to close, as its close button or Alt+F4 does.
fn close_request(
    ctx: &egui::Context,
    app: &mut EditorApp,
    frame: &mut eframe::Frame,
) -> Vec<egui::ViewportCommand> {
    let mut input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1440.0, 900.0))),
        ..Default::default()
    };
    input.viewports.insert(
        egui::ViewportId::ROOT,
        egui::ViewportInfo { events: vec![egui::ViewportEvent::Close], ..Default::default() },
    );
    let mut out = ctx.run_ui(input, |ui| eframe::App::ui(app, ui, frame));
    out.textures_delta.clear();
    commands(&out)
}

/// Each file with unsaved edits, open or kept in memory, listed once.
fn unsaved_files(app: &EditorApp) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for d in app.file_edits.iter().chain(app.doc.iter().filter(|d| d.dirty())) {
        if let Source::File(path, _) = &d.source
            && !out.contains(path)
        {
            out.push(path.clone());
        }
    }
    out
}

/// Writes in the client's queue.
fn writes_queued(app: &EditorApp) -> Vec<Request> {
    queued(app).into_iter().filter(|r| r.is_write()).collect()
}

/// The real disk for tests that write files. Every path the file dialog touches must lie in the
/// temp folder, and the sidebar lists no known folders or drives.
pub(super) struct TempDisk;

impl TempDisk {
    fn check(p: &Path) {
        let temp = std::env::temp_dir().to_string_lossy().to_lowercase();
        assert!(
            p.to_string_lossy().to_lowercase().starts_with(&temp),
            "outside the temp folder: {}",
            p.display()
        );
    }
}

impl FileSystem for TempDisk {
    fn list(&self, dir: &Path) -> Result<Vec<crate::file_dialog::fs::Entry>, String> {
        Self::check(dir);
        RealFs.list(dir)
    }
    fn places(&self) -> crate::file_dialog::fs::Places {
        Default::default()
    }
    fn is_dir(&self, p: &Path) -> bool {
        Self::check(p);
        p.is_dir()
    }
    fn is_file(&self, p: &Path) -> bool {
        Self::check(p);
        p.is_file()
    }
    fn create_dir(&self, p: &Path) -> Result<(), String> {
        Self::check(p);
        RealFs.create_dir(p)
    }
    fn create_dir_all(&self, p: &Path) -> Result<(), String> {
        Self::check(p);
        RealFs.create_dir_all(p)
    }
    fn rename(&self, from: &Path, to: &Path) -> Result<(), String> {
        Self::check(from);
        Self::check(to);
        RealFs.rename(from, to)
    }
}

/// The folder the open file dialog shows, once its listing has arrived.
pub(super) fn dialog_folder(app: &mut EditorApp) -> PathBuf {
    let d = app.file_dialog.as_mut().expect("the file dialog is open");
    assert!(d.settle(std::time::Duration::from_secs(5)), "listing arrived");
    d.loc.dir().expect("a folder").to_path_buf()
}

/// Type `name` into the open file dialog, press its primary button and run what it chose.
pub(super) fn pick(app: &mut EditorApp, name: &str) {
    let d = app.file_dialog.as_mut().expect("the file dialog is open");
    assert!(d.settle(std::time::Duration::from_secs(5)));
    d.name = name.to_owned();
    d.commit();
    assert!(d.settle(std::time::Duration::from_secs(5)));
    let outcome = d.result.take().unwrap_or_else(|| panic!("no choice: {:?}", d.name_error));
    app.finish_file_dialog(outcome);
    settle_actions(app);
}

/// Edits the open preset's level as a knob would.
fn edit(app: &mut EditorApp) {
    let level = app.doc.as_ref().unwrap().buf.to_value()["PRS LEVL"].as_i64().unwrap_or(0);
    app.apply(Action::SetLevel { value: (level + 3) % 100, begin: true });
    assert!(app.doc.as_ref().unwrap().dirty());
}

/// One action that writes, started as the UI starts it.
#[derive(Debug, Clone)]
enum WritePath {
    Store,
    Rename,
    Restore,
    /// Load to device from the library, for a preset file.
    LoadFile(PathBuf),
    /// Load to device from the library, for a user slot.
    LoadSlot(usize),
    /// Rename from the library, or a double-click on a user slot.
    RenameRow(usize),
}

impl WritePath {
    fn all(dir: &Path) -> Vec<Self> {
        let file = dir.join("Fixture Sky.rp360p");
        stompdeck_core::files::write_preset_file(&file, &clear_sky()).unwrap();
        vec![
            Self::Store,
            Self::Rename,
            Self::Restore,
            Self::LoadFile(file),
            Self::LoadSlot(4),
            Self::RenameRow(2),
        ]
    }

    fn start(&self, app: &mut EditorApp) {
        match self {
            Self::Store => app.ask_store(),
            Self::Rename => app.ask_rename(),
            Self::Restore => app.ask_restore(),
            Self::LoadFile(f) => app.load_row(Source::File(f.to_string_lossy().into_owned(), None)),
            Self::LoadSlot(n) => app.load_row(Source::User(*n)),
            Self::RenameRow(n) => {
                let name = app.lib.user[*n].name.clone().unwrap_or_default();
                app.rename_row(Source::User(*n), name);
            }
        }
    }

    /// How many times the action has run, judged by what it leaves behind. That is either its own
    /// confirmation dialog or the requests that put the preset into the unit's edit buffer.
    fn runs(&self, app: &EditorApp) -> usize {
        let src = app.doc.as_ref().map(|d| d.source.clone());
        let writes = writes_queued(app);
        match self {
            Self::Store => usize::from(matches!(app.dialog, Some(Dialog::Store { .. }))),
            Self::Rename => usize::from(matches!(app.dialog, Some(Dialog::Rename { .. }))),
            Self::Restore => usize::from(matches!(app.dialog, Some(Dialog::Restore { .. }))),
            Self::LoadFile(f) => {
                if src != Some(Source::File(f.to_string_lossy().into_owned(), None)) {
                    return 0;
                }
                let whole = crate::sync::full(&app.doc.as_ref().unwrap().buf);
                writes.iter().filter(|r| **r == whole).count()
            }
            Self::LoadSlot(n) => {
                if src != Some(Source::User(*n)) {
                    return 0;
                }
                let mc = Request::MoveComp { from: format!("banks/user/{n}"), to: "preset".into() };
                writes.iter().filter(|r| **r == mc).count()
            }
            Self::RenameRow(n) => usize::from(
                src == Some(Source::User(*n)) && matches!(app.dialog, Some(Dialog::Rename { .. })),
            ),
        }
    }

    /// Whether `d` is the confirmation dialog this action opens itself.
    fn own_dialog(&self, d: &Dialog) -> bool {
        matches!(
            (self, d),
            (Self::Store, Dialog::Store { .. })
                | (Self::Rename | Self::RenameRow(_), Dialog::Rename { .. })
                | (Self::Restore, Dialog::Restore { .. })
        )
    }
}

/// While connected, every action that writes runs at once, unsaved edits or not, and shows no
/// dialog but its own confirmation. Started again, it runs again.
#[test]
fn every_write_path_runs_without_another_dialog() {
    let dir = temp_dir("paths");
    for dirty in [false, true] {
        for path in WritePath::all(&dir) {
            let (ctx, mut app, mut frame) = unit();
            if dirty {
                edit(&mut app);
                app.client.as_mut().unwrap().clear_queue();
            }
            path.start(&mut app);
            frames(&ctx, &mut app, &mut frame, 3);
            assert!(app.dialog.as_ref().is_none_or(|d| path.own_dialog(d)), "{path:?}: {:?}", app.dialog);
            assert_eq!(path.runs(&app), 1, "{path:?} (edited {dirty}) ran once; queued {:?}", queued(&app));
            // A second start shows the confirmation or sends the preset again. A slot already on
            // the unit is not loaded twice.
            app.dialog = None;
            app.client.as_mut().unwrap().clear_queue();
            path.start(&mut app);
            frames(&ctx, &mut app, &mut frame, 3);
            let expect = usize::from(!matches!(path, WritePath::LoadSlot(_)));
            assert_eq!(path.runs(&app), expect, "{path:?}: second run; queued {:?}", queued(&app));
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Live edits, the master level and the USB levels go to the unit at once. The device-global
/// controls are live whenever a unit is connected and not busy.
#[test]
fn edits_and_device_globals_are_sent_at_once() {
    let (ctx, mut app, mut frame) = unit();
    edit(&mut app);
    frames(&ctx, &mut app, &mut frame, 2);
    let level = |r: &Request| matches!(r, Request::SetProp { path, .. } if path == "preset/PRS LEVL");
    assert_eq!(writes_queued(&app).iter().filter(|r| level(r)).count(), 1, "{:?}", queued(&app));
    assert!(app.dialog.is_none());
    for id in crate::globals::GlobalId::ALL {
        app.globals.get_mut(id).on_unit(10);
        assert_eq!(app.global_mode(Some(10)), Mode::Live, "{id:?}");
        app.client.as_mut().unwrap().clear_queue();
        app.set_global(id, 20, true);
        app.flush_globals_at(app.now() + 1.0, true);
        let sent = writes_queued(&app);
        assert!(
            sent.iter().any(|r| matches!(r, Request::SetProp { path, .. } if path == id.path())),
            "{id:?}: {sent:?}"
        );
    }
    let (_ctx, app, _frame) = headless();
    assert_eq!(app.global_mode(Some(10)), Mode::Off, "no unit: off");
}

/// The ways a preset is switched, each from an edited preset.
#[derive(Debug, Clone, Copy)]
enum Switch {
    LibraryUser,
    LibraryFactory,
    LibraryFile,
    Keyboard,
    UnitFootswitch,
    OpenFile,
    LoadToDevice,
}

const SWITCHES: [Switch; 7] = [
    Switch::LibraryUser,
    Switch::LibraryFactory,
    Switch::LibraryFile,
    Switch::Keyboard,
    Switch::UnitFootswitch,
    Switch::OpenFile,
    Switch::LoadToDevice,
];

/// Switches the editor to another preset the way `how` does and returns the source it should then
/// show.
fn switch(
    ctx: &egui::Context,
    app: &mut EditorApp,
    frame: &mut eframe::Frame,
    how: Switch,
    file: &Path,
) -> Source {
    let file_src = Source::File(file.to_string_lossy().into_owned(), None);
    match how {
        Switch::LibraryUser => {
            app.act(Action::Open(Source::User(1)));
            run_frame(ctx, app, frame, vec![]);
            Source::User(1)
        }
        Switch::LibraryFactory => {
            app.lib.factory[7].preset = Some(clear_sky());
            app.lib.factory[7].fresh = true;
            app.act(Action::Open(Source::Factory(7)));
            run_frame(ctx, app, frame, vec![]);
            Source::Factory(7)
        }
        Switch::LibraryFile => {
            app.act(Action::Open(file_src.clone()));
            run_frame(ctx, app, frame, vec![]);
            file_src
        }
        Switch::Keyboard => {
            app.lib.cursor = Some(2);
            run_frame(ctx, app, frame, vec![key_event(egui::Key::Enter, egui::Modifiers::NONE)]);
            run_frame(ctx, app, frame, vec![]);
            Source::User(2)
        }
        Switch::UnitFootswitch => {
            app.on_notification("np".into(), Some("system/LAST PRES".into()), Some(serde_json::json!(8)));
            let mut other = unit_preset();
            stompdeck_core::notify::apply_value(&mut other, "name", &serde_json::json!("Footswitched"));
            app.on_reply(Request::ReadContainer("preset".into()), Some(other.to_value()));
            run_frame(ctx, app, frame, vec![]);
            Source::EditBuffer
        }
        Switch::OpenFile => {
            // Open from the File menu takes the path, then opens the preset in it on the next
            // frame.
            app.act(Action::OpenPath(file.to_string_lossy().into_owned()));
            run_frame(ctx, app, frame, vec![]);
            run_frame(ctx, app, frame, vec![]);
            file_src
        }
        Switch::LoadToDevice => {
            app.load_row(Source::User(3));
            run_frame(ctx, app, frame, vec![]);
            Source::User(3)
        }
    }
}

/// No way of switching presets ever asks, whether the edited preset came from the unit or from a
/// file. The unit's preset drops its edits, as on the unit, and the file preset keeps them in
/// memory.
#[test]
fn switching_presets_never_asks() {
    let dir = temp_dir("switch");
    let file = dir.join("Switch target.rp360p");
    stompdeck_core::files::write_preset_file(&file, &clear_sky()).unwrap();
    let edited_file = dir.join("Edited.rp360p");
    let mut e = unit_preset();
    stompdeck_core::notify::apply_value(&mut e, "name", &serde_json::json!("Edited file"));
    stompdeck_core::files::write_preset_file(&edited_file, &e).unwrap();
    let edited_src = Source::File(edited_file.to_string_lossy().into_owned(), None);
    for from_file in [false, true] {
        for how in SWITCHES {
            let (ctx, mut app, mut frame) = unit();
            if from_file {
                app.apply(Action::Open(edited_src.clone()));
            }
            edit(&mut app);
            let from = app.doc.as_ref().unwrap().source.clone();
            let want = switch(&ctx, &mut app, &mut frame, how, &file);
            assert!(app.dialog.is_none(), "{how:?} from {from:?}: {:?}", app.dialog);
            let d = app.doc.as_ref().unwrap();
            assert_eq!(d.source, want, "{how:?} from {from:?}");
            assert!(!d.dirty(), "{how:?}: the new preset opens unedited");
            if from_file {
                assert!(app.is_edited(&from), "{how:?}: the file preset keeps its edits in memory");
                assert_eq!(unsaved_files(&app), vec![edited_file.to_string_lossy().into_owned()]);
            } else {
                assert!(!app.is_edited(&from), "{how:?}: the unit's preset leaves its edits behind");
                assert!(unsaved_files(&app).is_empty() && app.file_edits.is_empty());
            }
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// After a file preset is loaded to the unit and the unit reports the load, an edit followed by a
/// click on another preset still opens that preset at once, every time.
#[test]
fn a_loaded_file_preset_never_blocks_choosing_another() {
    let dir = temp_dir("loop");
    let file = dir.join("Fixture Sky.rp360p");
    stompdeck_core::files::write_preset_file(&file, &clear_sky()).unwrap();
    let (ctx, mut app, mut frame) = unit();
    app.load_row(Source::File(file.to_string_lossy().into_owned(), None));
    run_frame(&ctx, &mut app, &mut frame, vec![]);
    let on_unit = app.doc.as_ref().unwrap().buf.clone();
    app.on_reread(Reread::Load, on_unit);
    assert_eq!(app.doc.as_ref().unwrap().source, Source::EditBuffer);
    for target in [3, 4, 3, 1] {
        edit(&mut app);
        app.act(Action::Open(Source::User(target)));
        frames(&ctx, &mut app, &mut frame, 3);
        assert!(app.dialog.is_none(), "slot {target}: {:?}", app.dialog);
        assert_eq!(app.doc.as_ref().unwrap().source, Source::User(target));
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Edits to presets in an open bank file survive switching to other presets and reach the file
/// only through Save. Ctrl+S then writes the whole bank with every edited preset. A single preset
/// file behaves the same with the toolbar's Save.
#[test]
fn file_edits_survive_switching_and_are_saved_only_on_save() {
    let dir = temp_dir("bank");
    let bank = dir.join("Live set.rp360b");
    let mut three = vec![clear_sky(), unit_preset(), clear_sky()];
    stompdeck_core::notify::apply_value(&mut three[2], "name", &serde_json::json!("Third"));
    stompdeck_core::files::write_backup_file(&bank, &three).unwrap();
    let three = stompdeck_core::files::read_backup_file(&bank).unwrap();
    let path = bank.to_string_lossy().into_owned();
    let on_disk = || stompdeck_core::files::read_backup_file(&bank).unwrap();
    let (ctx, mut app, mut frame) = unit();
    app.apply(Action::OpenPath(path.clone()));
    let (b1, b2) = (Source::File(path.clone(), Some(1)), Source::File(path.clone(), Some(2)));
    app.apply(Action::Open(b1.clone()));
    edit(&mut app);
    let e1 = app.doc.as_ref().unwrap().buf.clone();
    app.apply(Action::Open(Source::User(4)));
    app.apply(Action::Open(b2.clone()));
    edit(&mut app);
    let e2 = app.doc.as_ref().unwrap().buf.clone();
    app.apply(Action::Open(b1.clone()));
    let d = app.doc.as_ref().unwrap();
    assert!(d.dirty() && d.buf == e1, "back on preset 2: its edit is there");
    assert!(app.is_edited(&b2));
    assert_eq!(on_disk(), three, "nothing written yet");
    assert_eq!(unsaved_files(&app), vec![path.clone()]);
    // Ctrl+S on a preset from a file saves its file.
    run_frame(&ctx, &mut app, &mut frame, vec![key_event(egui::Key::S, egui::Modifiers::COMMAND)]);
    run_frame(&ctx, &mut app, &mut frame, vec![]);
    assert!(app.dialog.is_none(), "{:?}", app.dialog);
    let saved = on_disk();
    assert_eq!((&saved[0], &saved[1], &saved[2]), (&three[0], &e1, &e2), "both edits saved");
    assert!(!app.is_edited(&b1) && !app.is_edited(&b2) && unsaved_files(&app).is_empty());

    // A single preset file, toolbar Save.
    let single = dir.join("Single.rp360p");
    stompdeck_core::files::write_preset_file(&single, &clear_sky()).unwrap();
    let before = stompdeck_core::files::read_preset_file(&single).unwrap();
    let s = Source::File(single.to_string_lossy().into_owned(), None);
    app.apply(Action::Open(s.clone()));
    edit(&mut app);
    let es = app.doc.as_ref().unwrap().buf.clone();
    app.apply(Action::Open(Source::User(4)));
    assert_eq!(stompdeck_core::files::read_preset_file(&single).unwrap(), before, "not saved yet");
    app.apply(Action::Open(s.clone()));
    app.save_file();
    settle_actions(&mut app);
    assert_eq!(stompdeck_core::files::read_preset_file(&single).unwrap(), es);
    assert!(!app.is_edited(&s));
    let _ = std::fs::remove_dir_all(dir);
}

/// Export as file writes a row as it currently is, edits included, and throws nothing away. The
/// open preset stays open with its edits, and the exported row keeps its unsaved edits.
#[test]
fn export_as_file_keeps_every_edit() {
    let dir = temp_dir("export-row");
    let file = dir.join("Source.rp360p");
    stompdeck_core::files::write_preset_file(&file, &clear_sky()).unwrap();
    let before = stompdeck_core::files::read_preset_file(&file).unwrap();
    let src = Source::File(file.to_string_lossy().into_owned(), None);
    let (ctx, mut app, mut frame) = unit();
    // The Export dialog starts in the folder Export used last.
    app.last_export_dir = Some(dir.clone());
    app.apply(Action::Open(src.clone()));
    edit(&mut app);
    let edited = app.doc.as_ref().unwrap().buf.clone();
    app.apply(Action::Open(Source::User(4)));
    edit(&mut app);
    let open = app.doc.as_ref().unwrap().buf.clone();
    app.file_system = Arc::new(TempDisk);
    app.ask_export(src.clone(), "Exported");
    let out = dir.join("Exported.rp360p");
    assert_eq!(dialog_folder(&mut app), dir);
    let d = app.file_dialog.as_ref().unwrap();
    assert_eq!((&d.purpose, d.name.as_str()), (&Purpose::Export(src.clone()), "Exported.rp360p"));
    press(&ctx, &mut app, &mut frame, "Save");
    settle_actions(&mut app);
    assert!(app.file_dialog.is_none());
    assert_eq!(stompdeck_core::files::read_preset_file(&out).unwrap(), edited, "exported with its edits");
    let d = app.doc.as_ref().unwrap();
    assert_eq!((&d.source, &d.buf), (&Source::User(4), &open), "the open preset is untouched");
    assert!(d.dirty() && app.is_edited(&src), "and every edit is still there");
    assert_eq!(stompdeck_core::files::read_preset_file(&file).unwrap(), before, "its own file unchanged");
    let _ = std::fs::remove_dir_all(dir);
}

/// The close button and Alt+F4 close the app at once, even with unsaved file edits and unstored
/// edits to the unit's presets. The edits are dropped and the files on disk stay unchanged.
#[test]
fn closing_never_asks_even_with_unsaved_file_edits() {
    let dir = temp_dir("close");
    let (a, b) = (dir.join("A.rp360p"), dir.join("B.rp360p"));
    for f in [&a, &b] {
        stompdeck_core::files::write_preset_file(f, &clear_sky()).unwrap();
    }
    let before = stompdeck_core::files::read_preset_file(&a).unwrap();
    let file = |f: &Path| Source::File(f.to_string_lossy().into_owned(), None);
    let (ctx, mut app, mut frame) = unit();
    edit(&mut app);
    app.apply(Action::Open(file(&a)));
    edit(&mut app);
    app.apply(Action::Open(file(&b)));
    edit(&mut app);
    assert_eq!(unsaved_files(&app).len(), 2, "one kept in memory, one open");
    let cmds = close_request(&ctx, &mut app, &mut frame);
    assert!(!cmds.contains(&egui::ViewportCommand::CancelClose), "closes at once: {cmds:?}");
    let out = frames(&ctx, &mut app, &mut frame, 20);
    assert!(app.dialog.is_none(), "{:?}", app.dialog);
    let texts = drawn_texts(&out);
    assert!(!texts.iter().any(|t| t.contains("Save changes")), "{texts:?}");
    for f in [&a, &b] {
        assert_eq!(stompdeck_core::files::read_preset_file(f).unwrap(), before, "{} unchanged", f.display());
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The Documents folder for the child run of `save_export_and_backup_start_in_the_default_folder`.
const CHILD_DOCUMENTS: &str = "STOMPDECK_TEST_CHILD_DOCUMENTS";

/// Save as, Export and Backup start in the default folder `<Documents>\Stompdeck`, created when a
/// file dialog first needs it, or in the folder the action wrote to last. A bare file name lands
/// in the folder the dialog shows, and a new default folder chosen in Settings moves them all.
/// Nothing is ever written into the working directory.
///
/// The checks run in a child process of this test binary with its own working directory and
/// Documents folder, because other tests run alongside this one.
#[test]
fn save_export_and_backup_start_in_the_default_folder() {
    if let Some(docs) = std::env::var_os(CHILD_DOCUMENTS) {
        return folder_checks(PathBuf::from(docs));
    }
    let root = temp_dir("folders");
    let (cwd, docs) = (root.join("working directory"), root.join("Documents"));
    std::fs::create_dir_all(&cwd).unwrap();
    let me = "app::write_paths_tests::save_export_and_backup_start_in_the_default_folder";
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([me, "--exact", "--nocapture", "--test-threads=1"])
        .current_dir(&cwd)
        .env(CHILD_DOCUMENTS, &docs)
        .output()
        .unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && text.contains("1 passed"), "{text}");
    let left: Vec<_> = std::fs::read_dir(&cwd).unwrap().flatten().map(|e| e.path()).collect();
    assert!(left.is_empty(), "written into the working directory: {left:?}");
    assert!(docs.join("Stompdeck").join("Typed.rp360p").is_file(), "the second run saved");
    let _ = std::fs::remove_dir_all(root);
}

/// The checks that `save_export_and_backup_start_in_the_default_folder` runs in its child process.
fn folder_checks(docs: PathBuf) {
    let cwd = std::env::current_dir().unwrap();
    assert!(cwd.ends_with("working directory"), "{}", cwd.display());
    let (_ctx, mut app, _frame) = unit();
    app.file_system = Arc::new(TempDisk);
    app.hooks.documents = Some(docs.clone());
    let home = docs.join("Stompdeck");
    assert_eq!(app.default_folder(), home);
    assert!(!home.exists(), "not made before it is needed");

    // Save as creates the missing default folder and saves a bare name there.
    edit(&mut app);
    app.ask_save_as();
    assert_eq!(dialog_folder(&mut app), home);
    assert!(home.is_dir());
    pick(&mut app, "Typed");
    assert!(home.join("Typed.rp360p").is_file());

    // Export starts there too, then in the folder it used last, which only Export remembers.
    app.ask_export(Source::User(1), "Row one");
    assert_eq!(dialog_folder(&mut app), home);
    let elsewhere = docs.join("Elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    pick(&mut app, &elsewhere.join("Row one").to_string_lossy());
    assert!(elsewhere.join("Row one.rp360p").is_file());
    app.ask_export(Source::User(2), "Row two");
    assert_eq!(dialog_folder(&mut app), elsewhere, "Export: where it wrote last");
    app.finish_file_dialog(Outcome::Cancelled);
    app.ask_save_as();
    assert_eq!(dialog_folder(&mut app), home, "Save as keeps its own folder");
    app.finish_file_dialog(Outcome::Cancelled);

    // Backup all uses the Backups folder inside the default folder.
    let backups = home.join("Backups");
    assert_eq!(PathBuf::from(app.default_backup_path()).parent(), Some(backups.as_path()));
    let any = app.lib.user.iter().find_map(|s| s.preset.clone()).unwrap();
    // With every slot known and fresh, the backup is written at once.
    for slot in app.lib.user.iter_mut() {
        slot.preset.get_or_insert_with(|| any.clone());
        slot.fresh = true;
    }
    let bank = backups.join("Typed bank.rp360b");
    app.apply(Action::StartBackup(bank.to_string_lossy().into_owned()));
    assert!(bank.is_file(), "{:?}", app.backup_done);

    // A default folder chosen from Settings becomes the start of every dialog and shows on the
    // Files tab.
    assert!(app.set_files_folder(Path::new("relative")).is_err());
    let chosen = docs.join("Chosen");
    std::fs::create_dir_all(&chosen).unwrap();
    app.open_file_dialog(Purpose::DefaultFolder);
    assert_eq!(dialog_folder(&mut app), home);
    app.file_dialog.as_mut().unwrap().navigate(crate::file_dialog::names::Loc::Dir(chosen.clone()));
    assert_eq!(dialog_folder(&mut app), chosen);
    pick(&mut app, "");
    assert_eq!(app.lib.files_dir, chosen);
    assert_eq!(app.save_dir(SaveKind::SaveAs), chosen);
    assert_eq!(app.save_dir(SaveKind::Export), chosen);
    assert_eq!(app.save_dir(SaveKind::Backup), chosen.join("Backups"));

    let left: Vec<_> = std::fs::read_dir(&cwd).unwrap().flatten().map(|e| e.path()).collect();
    assert!(left.is_empty(), "written into the working directory: {left:?}");
}

/// Settings shows exactly the expected rows, in order and with the device section first. The
/// device header says when no unit is connected.
#[test]
fn settings_has_exactly_its_rows() {
    for connected in [false, true] {
        let (ctx, mut app, mut frame) = if connected { unit() } else { headless() };
        app.settings_open = true;
        let out = frames(&ctx, &mut app, &mut frame, 5);
        let texts = drawn_texts(&out);
        let header = if connected { "DEVICE · USB AUDIO" } else { "DEVICE · USB AUDIO · NOT CONNECTED" };
        assert!(texts.iter().any(|t| t == header), "{header}: {texts:?}");
        let device = ["USB record level", "USB play mix"];
        let app_rows = [
            "Connect to the unit at start",
            "UI scale",
            "Reduce motion",
            "Default folder for files",
            "Log file",
            "Check for updates at start",
            "Updates",
        ];
        let mut rows = settings_row_labels(&ctx, &out);
        rows.sort();
        let mut want: Vec<String> = device.iter().chain(&app_rows).map(|r| r.to_string()).collect();
        want.sort();
        assert_eq!(rows, want, "the rows (connected {connected})");
        // The rows of each section, in order, the device section first.
        let at = |row: &str| texts.iter().position(|t| t == row).unwrap();
        assert!(device.windows(2).all(|w| at(w[0]) < at(w[1])), "order {device:?}");
        assert!(app_rows.windows(2).all(|w| at(w[0]) < at(w[1])), "order {app_rows:?}");
        let section = texts.iter().position(|t| t == "APP").expect("the App section");
        assert!(at(header) < at(device[0]) && section < at(app_rows[0]) && at(device[1]) < section);
    }
}

/// The row labels the Settings sheet drew. Only text in the row-label font that starts at the
/// sheet's left padding counts, as the editor under the sheet uses the same font elsewhere.
fn settings_row_labels(ctx: &egui::Context, out: &egui::FullOutput) -> Vec<String> {
    let label_x = ctx.content_rect().right() - crate::panels::settings::SHEET_W + 20.0;
    let label_font = crate::theme::ui(600, 13.0);
    fn walk(s: &egui::Shape, v: &mut Vec<(egui::Pos2, std::sync::Arc<egui::Galley>)>) {
        match s {
            egui::Shape::Text(t) => v.push((t.pos, t.galley.clone())),
            egui::Shape::Vec(all) => all.iter().for_each(|s| walk(s, v)),
            _ => {}
        }
    }
    let mut texts = Vec::new();
    out.shapes.iter().for_each(|c| walk(&c.shape, &mut texts));
    texts
        .into_iter()
        .filter(|(pos, g)| {
            (pos.x + g.rect.left() - label_x).abs() < 2.0
                && g.job.sections.first().is_some_and(|s| s.format.font_id == label_font)
        })
        .map(|(_, g)| g.text().to_owned())
        .collect()
}
