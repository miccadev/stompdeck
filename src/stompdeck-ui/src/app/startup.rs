// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — building the editor
// Copyright (C) 2026 Micca Dev
//
// Builds the editor state at start-up from the saved settings, opens a file named on the
// command line, and takes what a later start of the app hands over.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicU16;
use std::sync::mpsc::Receiver;

use eframe::egui;
use stompdeck_core::model::Catalog;
use stompdeck_look::instance::Request as Handover;

#[cfg(test)]
use super::TestHooks;
use super::bank::USER_CACHE_EVERY;
use super::settings::log_file_path;
use super::{Action, ConsoleState, Dir, EditorApp, Library, TapState};
use crate::doc::Source;
use crate::globals::Globals;

/// Splits a file argument from the command line. `FILE#N` names the Nth preset of a .rp360b
/// bank, counted from 1. Returns the path and the preset index counted from 0.
pub fn split_file_arg(arg: &str) -> (&str, Option<usize>) {
    match arg.rsplit_once('#') {
        Some((path, n)) => match n.parse::<usize>() {
            Ok(n) => (path, Some(n.saturating_sub(1))),
            Err(_) => (arg, None),
        },
        None => (arg, None),
    }
}

/// Opens the log file for appending, creating its folder first.
fn open_log_file(path: &Path) -> Option<std::io::BufWriter<std::fs::File>> {
    std::fs::create_dir_all(path.parent()?)
        .and_then(|()| std::fs::OpenOptions::new().create(true).append(true).open(path))
        .ok()
        .map(|f| std::io::BufWriter::with_capacity(64 * 1024, f))
}

impl EditorApp {
    /// Builds the editor from the saved settings, not yet connected. `auto_connect` names a port
    /// to connect to at once, and `startup_open` is a file from the command line.
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        auto_connect: Option<String>,
        startup_open: Option<String>,
    ) -> Self {
        crate::theme::install_fonts(&cc.egui_ctx);
        crate::theme::install_style(&cc.egui_ctx);
        // The app handles zoom itself in `scale`, including the Ctrl shortcuts.
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let settings = crate::settings::Settings::load();
        let path = log_file_path();
        // Tests never write into the user's log file.
        let file = if cfg!(test) { None } else { open_log_file(&path) };
        // The Files tab starts in the default folder for files, never the working directory.
        let files_dir = crate::folders::default_folder(
            settings.files_folder.as_deref().map(Path::new),
            crate::folders::documents_dir(),
        );
        let mut app = Self {
            ctx: cc.egui_ctx.clone(),
            started: std::time::Instant::now(),
            last_port_count: 0,
            mock_connect: false,
            scan_rx: None,
            client: None,
            port: None,
            firmware: None,
            unit_id: None,
            window_title: crate::APP_NAME.to_owned(),
            handover: None,
            // Start each run from a new frame id, as the unit drops a frame that repeats the
            // previous tx id.
            txid: Arc::new(AtomicU16::new(txid_seed())),
            next_request_id: 0,
            conn_lost: false,
            offline: false,
            not_ready: None,
            connect_at_start: settings.connect_at_start.unwrap_or(true),
            auto_connect_on: false,
            next_scan_at: 0.0,
            link_error: None,
            retry_quietly: false,
            auto_connect_allowed: false,
            last_comm_error: None,
            was_ready: false,
            recovering: false,
            resume_read_all: None,
            edit_buffer_shown: false,
            edit_buffer_retried: false,
            unit_busy: false,
            unit_held: false,
            held_reads: Vec::new(),
            globals: Globals::default(),
            last_tx: -1.0,
            last_rx: -1.0,
            catalog: None,
            lib: Library::new(files_dir),
            doc: None,
            clipboard: None,
            backup: None,
            backup_done: None,
            backup_failed: None,
            backup_error: None,
            last_backup_dir: settings.last_backup_dir.as_ref().map(PathBuf::from),
            last_save_dir: settings.last_save_dir.as_ref().map(PathBuf::from),
            last_export_dir: settings.last_export_dir.as_ref().map(PathBuf::from),
            files_folder: settings.files_folder.as_ref().map(PathBuf::from),
            file_dialog: None,
            // Tests give the file dialog a disk of their own and never touch the real one.
            #[cfg(test)]
            file_system: std::sync::Arc::new(crate::file_dialog::fs::MemFs::new()),
            #[cfg(not(test))]
            file_system: std::sync::Arc::new(crate::file_dialog::real::RealFs),
            dialog_places: settings.file_dialogs.clone(),
            recent_folders: settings.recent_folders.iter().map(PathBuf::from).collect(),
            restore_src: None,
            backup_replaces: None,
            restore: None,
            restore_done: None,
            console: ConsoleState::new(file),
            dialog: None,
            toasts: Vec::new(),
            next_toast: 0,
            settings_open: false,
            tap: TapState::default(),
            board_drag: None,
            picker: None,
            picker_places: settings.pickers.clone(),
            dock_rect: None,
            board_scroll: 0.0,
            marker_focused: false,
            ctrl_tab: Default::default(),
            exp_mode: 0,
            hover_ctrl_target: None,
            reduce_motion: settings.reduce_motion,
            splash: Some(crate::panels::splash::Splash::new()),
            #[cfg(any(test, feature = "dev-tools"))]
            preview: Default::default(),
            ui_scale: settings.ui_scale,
            updates: crate::panels::updates::session_updates(),
            update_pref: settings.check_updates_at_start,
            check_updates_at_start: crate::update::check_at_start(
                settings.check_updates_at_start,
                crate::update::read_install_defaults().as_deref(),
            ),
            skipped_version: settings.skipped_version.clone(),
            saved_settings: settings.clone(),
            file_edits: Vec::new(),
            synced: None,
            reread: None,
            reread_next: None,
            writes_after_reread: false,
            reread_due: None,
            missing_paths: Vec::new(),
            missing_checking: Vec::new(),
            unit_only: Default::default(),
            gesture: None,
            deferred: Vec::new(),
            pedal_watch: Default::default(),
            safety: Default::default(),
            pedal_moved: None,
            own_moves: Vec::new(),
            cache_dir: None,
            cache_written: std::sync::mpsc::channel(),
            user_cache_dirty: false,
            user_cache_saved: -USER_CACHE_EVERY,
            saved_user_model: None,
            bank_sync_started: false,
            bank_check_due: false,
            factory_saved: false,
            open_after_read: None,
            doc_mirrors_unit: false,
            store_pending: None,
            unit_slot: None,
            auto_connect,
            actions: Vec::new(),
            #[cfg(test)]
            hooks: TestHooks::default(),
        };
        app.log(
            Dir::Info,
            format!("{} {} started, log file {}", crate::APP_NAME, env!("CARGO_PKG_VERSION"), path.display()),
        );
        app.load_catalog();
        if let Some(arg) = startup_open {
            app.open_arg(arg);
        }
        app
    }

    /// Opens a file named on the command line as `FILE` or `FILE#N`. It never asks first, as
    /// edits to the open preset are kept as with any other switch.
    fn open_arg(&mut self, arg: String) {
        let (path, idx) = split_file_arg(&arg);
        let path = path.to_owned();
        self.act(Action::OpenPath(path.clone()));
        if let Some(i) = idx {
            self.act(Action::Open(Source::File(path, Some(i))));
        }
    }

    /// Sets the channel on which later starts of the app pass their requests.
    pub fn set_handover(&mut self, rx: Receiver<Handover>) {
        self.handover = Some(rx);
    }

    /// Handles a request from a later start of the app. The window comes to the front, restored
    /// if minimised, and opens the file if one was passed.
    pub fn forwarded(&mut self, ctx: &egui::Context, request: Handover) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        if let Handover::Open(arg) = request {
            self.log(Dir::Info, format!("opened from a second start: {arg}"));
            self.open_arg(arg);
        }
    }

    fn load_catalog(&mut self) {
        let c = Catalog::shipped();
        self.log(
            Dir::Info,
            format!("catalogue: {} blocks, {} models, built in", c.blocks.len(), c.model_count()),
        );
        self.catalog = Some(c);
    }
}

/// A starting frame id taken from the clock, so it differs from run to run.
pub(super) fn txid_seed() -> u16 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos() ^ d.as_secs() as u32);
    (nanos % 30_000) as u16 + 1_000
}
