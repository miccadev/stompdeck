// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — application state and device I/O
// Copyright (C) 2026 Micca Dev
//
// The editor's state, from the link to the unit to the open preset and its dialogs. Each area of
// the work lives in one of the modules below.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! The window's regions are drawn in `panels`, and the dialogs, notices, picker window and
//! Settings sheet in `overlays`. Both add their methods to [`EditorApp`].

mod backup;
mod bank;
mod connection;
mod device_globals;
mod edits;
mod file_choice;
mod file_edits;
mod frame;
mod keyboard;
mod link;
mod picker;
mod safety_read;
mod settings;
mod startup;
mod types;
mod unit_sync;
mod write_paths;

#[cfg(test)]
mod file_choice_tests;
#[cfg(test)]
mod link_bench;
#[cfg(test)]
mod sim_tests;
#[cfg(test)]
mod switch_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod write_paths_tests;

pub use types::*;

#[cfg(any(test, feature = "dev-tools"))]
pub(crate) use backup::FIXTURE_BANK;
pub(crate) use backup::slot_list;
#[cfg(test)]
pub(crate) use connection::TEST_UNIT;
#[cfg(test)]
pub(crate) use picker::{picker_can_undo, picker_needs_step};
pub use settings::{data_dir, log_file_path, migrate_data_dir};
pub use startup::split_file_arg;

use std::path::PathBuf;
use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicU16;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use eframe::egui;
use serde_json::Value;
#[cfg(test)]
use stompdeck_core::client::ClientEvent;
use stompdeck_core::client::DeviceClient;
use stompdeck_core::model::{Catalog, DevicePreset, USER_PRESET_COUNT};
use stompdeck_core::protocol::Request;
use stompdeck_core::transport::PortCandidate;
use stompdeck_look::instance::Request as Handover;

use crate::doc::{Doc, Source};
use crate::globals::Globals;
use bank::CacheWritten;

/// Number of slots in a bank, the same for user and factory.
pub const SLOTS: usize = USER_PRESET_COUNT as usize;

/// Console lines kept in memory. The log file keeps every line.
const MAX_LOG: usize = 5000;

/// Height of the title bar at the top of the window.
pub const TITLEBAR_H: f32 = 48.0;

/// Height of the toolbar under the title bar.
pub const TOOLBAR_H: f32 = 40.0;

/// Strips blanks and the quotes that Explorer's "Copy as path" puts around a path.
pub fn clean_path(s: &str) -> &str {
    s.trim().trim_matches('"')
}

/// The editor as an eframe app. Each frame draws the window, then runs the queued actions and the
/// work on the link to the unit.
pub struct EditorApp {
    /// The window's egui context, which other threads use to wake it.
    pub ctx: egui::Context,
    /// The app clock counts from this moment.
    started: std::time::Instant,
    // connection
    /// Number of ports the last scan found. The scan is logged again only when it changes.
    last_port_count: usize,
    /// The last connection was to the mock port from `--connect MOCK`. A scan never finds that
    /// port, so Connect and Retry open it again directly.
    mock_connect: bool,
    /// A port scan running on its own thread.
    scan_rx: Option<Receiver<Result<Vec<PortCandidate>, String>>>,
    /// The device client while a port is open.
    pub client: Option<DeviceClient>,
    /// The open port's name.
    pub port: Option<String>,
    /// The unit's firmware version, from the handshake.
    pub firmware: Option<u32>,
    /// The unit's model from its root `ID`, `RP360XP` or `RP360`. It is read with `rc ""` right
    /// after the handshake.
    pub unit_id: Option<String>,
    /// The window title as last set.
    window_title: String,
    /// Requests from later starts of the app, such as opening a file.
    handover: Option<Receiver<Handover>>,
    /// Next frame id on the wire, shared with the client.
    txid: Arc<AtomicU16>,
    /// Next request id, carried over from one client to the next.
    next_request_id: u32,
    /// The connection was lost and the "Connection lost" notice shows.
    pub conn_lost: bool,
    /// The user chose to work offline, with the Files tab only.
    pub offline: bool,
    /// Why the handshake failed, for the "Device not ready" dialog.
    pub not_ready: Option<String>,
    /// The "Connect to the unit at start" setting.
    pub connect_at_start: bool,
    /// Look for the unit by its USB ids and connect when it appears. Disconnect turns it off.
    auto_connect_on: bool,
    /// App time of the next look for the unit.
    next_scan_at: f64,
    /// Title and help text when the unit was found but could not be used. Nothing more is tried
    /// until the user picks Retry or Connect.
    pub link_error: Option<(String, String)>,
    /// Set by Continue offline after an error. The app keeps trying every few seconds without
    /// showing messages.
    retry_quietly: bool,
    /// Only [`Self::start_auto_connect`] sets this, so tests and screenshots never look for a
    /// real unit.
    auto_connect_allowed: bool,
    /// The last link error, used for the plain-words reason and to log a repeated error once.
    last_comm_error: Option<String>,
    /// This connection reached Ready, so a later drop counts as a lost connection rather than a
    /// failed connect.
    was_ready: bool,
    /// The app is reconnecting by itself after a lost connection. A failed handshake is retried
    /// instead of ending in "Device not ready". Cleared by Ready, Work offline or Disconnect.
    recovering: bool,
    /// Which slots "Read all user presets again" had read when the connection was lost. The read
    /// carries on with the rest after the reconnect.
    resume_read_all: Option<Vec<bool>>,
    /// The edit buffer has been read on this connection, so the splash may close.
    pub edit_buffer_shown: bool,
    /// The first read of the edit buffer failed and was sent again. If that fails too, start-up
    /// goes on without it.
    edit_buffer_retried: bool,
    /// The unit reported `system/MODE` 1, its tuner. Nothing is sent while this is set, and the
    /// editing controls look disabled.
    pub unit_busy: bool,
    /// The unit reported `system/MODE` 2. That is Preset Bypass, or footswitches 1 and 2 held on
    /// the way to the tuner. A request that arrives while the switches are held is answered late
    /// and ends the tuner, so the app starts no reads of its own. Edits still go out.
    pub unit_held: bool,
    /// Reads asked for while the unit was busy, or taken off the queue when it became busy. They
    /// go out once it reports MODE 0 again. Writes are never held.
    held_reads: Vec<Request>,
    /// Settings of the unit itself, such as master level and USB audio, which are not preset data.
    pub globals: Globals,
    /// App time of the last frame sent.
    pub last_tx: f64,
    /// App time of the last frame received.
    pub last_rx: f64,
    // data
    /// The device catalogue compiled into the app.
    pub catalog: Option<Catalog>,
    /// The library panel and both banks.
    pub lib: Library,
    /// The open preset with its undo history.
    pub doc: Option<Doc>,
    /// The preset held by Copy preset, for Paste preset.
    pub clipboard: Option<DevicePreset>,
    /// "Backup all" while it runs.
    pub backup: Option<BackupJob>,
    /// File and preset count of the last backup written.
    pub backup_done: Option<(String, usize)>,
    /// User slots the last backup could not read. No file was written.
    pub backup_failed: Option<Vec<usize>>,
    /// The last backup could not write its file.
    pub backup_error: Option<String>,
    /// A backup file the user chose in the file dialog and agreed to replace.
    pub backup_replaces: Option<String>,
    /// Folder of the last backup, kept in the settings.
    pub last_backup_dir: Option<PathBuf>,
    /// Folder Save as wrote to last, kept in the settings.
    pub last_save_dir: Option<PathBuf>,
    /// Folder Export wrote to last, kept in the settings.
    pub last_export_dir: Option<PathBuf>,
    /// The "Default folder for files" setting. `None` means `Documents\Stompdeck`.
    pub files_folder: Option<PathBuf>,
    /// The open file dialog, drawn above any other dialog.
    pub file_dialog: Option<crate::file_dialog::FileDialog>,
    /// The disk the file dialog reads. Tests use a disk in memory.
    pub file_system: std::sync::Arc<dyn crate::file_dialog::fs::FileSystem>,
    /// Last folder and size of the file dialog for each action, kept in the settings.
    pub dialog_places: std::collections::BTreeMap<String, crate::settings::DialogPlace>,
    /// Folders the file dialogs used recently, newest first, kept in the settings.
    pub recent_folders: Vec<PathBuf>,
    /// The `.rp360b` file loaded for the Restore dialog, with its presets in slot order.
    pub restore_src: Option<(String, Vec<DevicePreset>)>,
    /// "Restore all" while it runs.
    pub restore: Option<RestoreJob>,
    /// Presets written and slots that failed in the last restore.
    pub restore_done: Option<(usize, Vec<usize>)>,
    // ui
    /// The console and the log file.
    pub console: ConsoleState,
    /// The open dialog.
    pub dialog: Option<Dialog>,
    /// Notices on screen, oldest first. At most five are kept.
    pub toasts: Vec<Toast>,
    /// Id of the last notice.
    next_toast: u64,
    /// The Settings sheet is open.
    pub settings_open: bool,
    /// Tap tempo.
    pub tap: TapState,
    /// A pedalboard item being dragged.
    pub board_drag: Option<BoardDrag>,
    /// Pedalboard horizontal scroll offset.
    pub board_scroll: f32,
    /// The amp position marker has keyboard focus, so the arrow keys move the amp instead of the
    /// selection.
    pub marker_focused: bool,
    /// The selected controller tab.
    pub ctrl_tab: crate::panels::controllers::CtrlTab,
    /// Mode of the Expression tab. 0 is EXP, 1 is EXP 2 and 2 is V-Switch.
    pub exp_mode: usize,
    /// The floating picker window, which leaves the rest of the window usable.
    pub picker: Option<PickerState>,
    /// Where each kind of picker was last, kept in the settings.
    pub picker_places: std::collections::BTreeMap<String, crate::settings::PickerPlace>,
    /// The editor area under the pedalboard, where a docked picker goes.
    pub dock_rect: Option<egui::Rect>,
    /// Target of the hovered controller card, outlined on the pedalboard.
    pub hover_ctrl_target: Option<String>,
    /// The "Reduce motion" setting turns off fades and animations.
    pub reduce_motion: bool,
    /// The start-up splash. `None` once it has closed, and always in screenshots and tests.
    pub splash: Option<crate::panels::splash::Splash>,
    /// What the screenshot mode and tests draw instead of the real state. Only builds with the
    /// `dev-tools` feature and tests have it.
    #[cfg(any(test, feature = "dev-tools"))]
    pub preview: Preview,
    /// The UI scale setting. `None` means Auto.
    pub ui_scale: Option<f32>,
    /// This run's update check. Its result is kept until the app closes.
    pub updates: crate::update::Updates,
    /// The user's own choice for "Check for updates at start". `None` until they change it.
    pub update_pref: Option<bool>,
    /// The setting in effect. It is `update_pref` if set, else the installer's default, else on.
    pub check_updates_at_start: bool,
    /// The version the user chose to skip, kept in the settings.
    pub skipped_version: Option<String>,
    saved_settings: crate::settings::Settings,
    /// Edited presets from files that are not open. They stay in memory until Save writes them
    /// or the app closes.
    pub file_edits: Vec<Doc>,
    /// What the unit's edit buffer holds, as last sent or read. While it is `Some`, the open
    /// preset mirrors the unit and edits are diffed against it and sent. `None` means the preset
    /// lives only in the editor.
    pub synced: Option<DevicePreset>,
    /// The user slot and preset of a store in flight.
    store_pending: Option<(usize, DevicePreset)>,
    /// The user slot the unit is on, from `system/LAST PRES` or the editor's last load or store.
    pub unit_slot: Option<usize>,
    /// Why the edit buffer is being read again after a change on the unit, and why it must be
    /// read once more when that reply arrives.
    reread: Option<Reread>,
    reread_next: Option<Reread>,
    /// A preset write went out while that read was in flight, so its reply is out of date.
    writes_after_reread: bool,
    /// A read of the edit buffer that waits for the unit to settle, with its due time and
    /// reason. Each new message from the unit pushes it back.
    reread_due: Option<(f64, Reread)>,
    /// Paths the unit reported that the editor's copy lacks. The first list waits for the next
    /// read of the edit buffer, the second belongs to the read in flight.
    missing_paths: Vec<String>,
    missing_checking: Vec<String>,
    /// Paths the unit reports although its own preset has no such value, such as `fx/TONE` from
    /// the `cmpr.CS COMP` knob. They are ignored rather than read again on every step.
    unit_only: std::collections::HashSet<String>,
    /// Device path of the control the user is dragging, such as `preset/fxc/4/fx/RVB LEVL`, and
    /// the values the unit sent meanwhile. Those are applied when the drag ends, so the last
    /// writer wins.
    gesture: Option<String>,
    deferred: Vec<(String, Value)>,
    /// The values the client polls for the expression pedal, as last set.
    pedal_watch: crate::pedal_poll::Targets,
    /// Reads the edit buffer again on window focus and after a quiet spell, in case a change
    /// was missed.
    pub(crate) safety: safety_read::SafetyNet,
    /// The value the pedal last moved, as a path from the preset root, and when. Its knob shows
    /// the value bubble for a moment.
    pedal_moved: Option<(String, f64)>,
    /// Stores the editor sent as `mc`, with source, target and time. The unit's `cm` for them is
    /// not a change made on the unit.
    own_moves: Vec<(String, String, f64)>,
    /// Folder of the saved banks. `None` turns them off, as in tests and screenshots.
    cache_dir: Option<PathBuf>,
    /// Results from the threads that write saved banks, logged each frame.
    cache_written: (std::sync::mpsc::Sender<CacheWritten>, Receiver<CacheWritten>),
    /// The user bank changed since it was last saved, and the app time of that save.
    user_cache_dirty: bool,
    user_cache_saved: f64,
    /// Model of the saved user bank that was loaded at start.
    saved_user_model: Option<String>,
    /// The bank check and reads for this connection have started. They wait for the model.
    bank_sync_started: bool,
    /// The check of the saved user presets waits for the splash to close.
    bank_check_due: bool,
    /// The factory bank in `lib.factory` is saved, or was loaded from the saved copy.
    factory_saved: bool,
    /// A slot the user opened before it was read, opened when its read arrives.
    open_after_read: Option<Source>,
    /// When the unit went away, the open preset was its edit buffer with no unsent edits. The
    /// next read of the edit buffer replaces it.
    doc_mirrors_unit: bool,
    /// A port named on the command line, connected on the first frame.
    pub auto_connect: Option<String>,
    /// Actions queued this frame by [`Self::act`].
    actions: Vec<Action>,
    /// Switches for tests.
    #[cfg(test)]
    pub(crate) hooks: TestHooks,
}

/// What the screenshot mode and tests draw instead of the real state. Every field is off in the
/// app itself.
#[derive(Debug, Default)]
pub struct Preview {
    /// Fixed pixels per point. Settings are never saved and no update check runs while it is set.
    pub ppp: Option<f32>,
    /// Draws as if a unit were connected. There is no client, so nothing can be sent.
    pub unit: bool,
    /// Draws the pedalboard as if chain slot `.0` were being dragged to place `.1`.
    pub drag: Option<(usize, usize)>,
    /// Keeps the Settings sheet scrolled to its end, to show the App rows.
    pub settings_scroll_end: bool,
}

/// The preview state of a build without the `dev-tools` feature: all off.
#[cfg(not(any(test, feature = "dev-tools")))]
const NO_PREVIEW: Preview = Preview { ppp: None, unit: false, drag: None, settings_scroll_end: false };

impl EditorApp {
    /// The preview state, all off in the app itself.
    pub fn preview(&self) -> &Preview {
        #[cfg(any(test, feature = "dev-tools"))]
        return &self.preview;
        #[cfg(not(any(test, feature = "dev-tools")))]
        &NO_PREVIEW
    }
}

/// Hooks the tests can switch on in the app.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct TestHooks {
    /// Client events as the app handled them, with their time.
    pub events: Option<Vec<(std::time::Instant, ClientEvent)>>,
    /// Writes for which this returns false are refused and never sent.
    pub write_guard: Option<fn(&Request) -> bool>,
    /// Builds the client read-only, for diagnostics that must write nothing.
    pub read_only: bool,
    /// Writes the guard refused.
    pub refused: Vec<Request>,
    /// This test's link-state file, which carries frame ids from one run to the next.
    pub link_state: Option<PathBuf>,
    /// Set it to cut the port. The transport then fails as if the unit were unplugged.
    pub cut: Option<Arc<AtomicBool>>,
    /// Times the client asked the window for a repaint.
    pub wakes: Arc<std::sync::atomic::AtomicUsize>,
    /// How often the user bank was saved to disk.
    pub user_saves: usize,
    /// Where the pedalboard drew each pedal's LED in the last frame, by chain key.
    pub board_leds: Vec<(String, egui::Rect)>,
    /// The same for the footswitches, such as a wah's toe button.
    pub board_switches: Vec<(String, egui::Rect)>,
    /// The pedals the pedalboard painted in the last frame.
    pub board_pedals: Vec<PaintedPedal>,
    /// The editor's large pedal as painted in the last frame.
    pub big_pedal: Option<PaintedPedal>,
    /// The landing slot drawn while a pedalboard item is dragged.
    pub landing_slot: Option<egui::Rect>,
    /// Turns off the expression pedal reads, to measure what they cost.
    pub no_pedal_watch: bool,
    /// Receives the time of every call to the client's notifier, which is when the client thread
    /// hands over new events. The timing tests measure from there.
    pub wake_times: Option<std::sync::mpsc::Sender<std::time::Instant>>,
    /// The Documents folder set by the test. The default folder for files is `Stompdeck` inside
    /// it.
    pub documents: Option<PathBuf>,
}

/// How a pedal was painted, for tests.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PaintedPedal {
    /// Its chain key.
    pub key: String,
    /// Painted as switched on. A pedal that is off is dimmed with its LED dark.
    pub on: bool,
    /// With a status LED.
    pub led: bool,
    /// Where it was painted.
    pub rect: egui::Rect,
}

/// Why the edit buffer is read again with `rc preset`. A stronger reason replaces a weaker one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Reread {
    /// The buffer changed in a way one value cannot express, such as a new model or chain. Take
    /// the unit's copy but keep the stored copy and the undo history, so the preset shows as
    /// modified.
    Refresh,
    /// The unit stored its buffer. Take it as the clean, stored state.
    Stored,
    /// The unit loaded another preset. Open it as the edit buffer.
    Load,
}

/// Background bank checks and reads wait this long after any edit or input.
const BACKGROUND_PAUSE: Duration = Duration::from_secs(1);

impl EditorApp {
    /// App time in seconds since start-up.
    pub fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    /// Moves the app clock forward by `secs`.
    #[cfg(test)]
    pub(crate) fn advance_clock(&mut self, secs: f64) {
        self.started -= Duration::from_secs_f64(secs);
    }

    /// Adds a console line and writes it to the log file. Error lines are flushed at once.
    pub fn log(&mut self, dir: Dir, text: impl Into<String>) {
        let c = &mut self.console;
        if c.lines.len() >= MAX_LOG {
            c.lines.pop_front();
            c.selected = c.selected.and_then(|s| s.checked_sub(1));
        }
        let t = self.started.elapsed().as_secs_f64();
        let text = text.into();
        if let Some(f) = &mut c.file {
            use std::io::Write;
            let _ = writeln!(f, "{} {:3} {text}", clock(t), dir.tag());
            c.file_dirty = true;
        }
        if dir == Dir::Error {
            c.last_error_at = t;
            c.flush_file();
        }
        c.lines.push_back(LogLine { t, dir, text });
    }

    /// Logs a trace line, but only in builds with the `dev-trace` feature.
    pub(super) fn trace(&mut self, text: impl Into<String>) {
        if cfg!(feature = "dev-trace") {
            let text = text.into();
            self.log(Dir::Info, format!("TRACE {text}"));
        }
    }

    /// Queues an action. Actions run in order at the end of the frame.
    pub fn act(&mut self, a: Action) {
        self.actions.push(a);
    }

    /// Shows a notice. An error notice without an action of its own gets a "Details" button that
    /// opens the console, and its text goes to the log.
    pub fn toast(
        &mut self,
        kind: ToastKind,
        title: impl Into<String>,
        body: impl Into<String>,
        action: Option<(String, Action)>,
    ) {
        self.next_toast += 1;
        let title = title.into();
        let body = body.into();
        let action = if kind == ToastKind::Error && action.is_none() {
            self.log(Dir::Error, format!("{title}: {body}"));
            Some(("Details".into(), Action::ShowConsole))
        } else {
            action
        };
        let t = Toast { kind, title, body, action, created: self.now(), id: self.next_toast };
        self.toasts.push(t);
        if self.toasts.len() > 5 {
            self.toasts.remove(0);
        }
    }

    /// Name of the open preset, empty when none is open.
    pub fn doc_name(&self) -> String {
        self.doc.as_ref().and_then(|d| d.buf.name()).unwrap_or("").to_owned()
    }

    /// The user slot the open preset belongs to, if any.
    pub fn doc_slot(&self) -> Option<usize> {
        match self.doc.as_ref()?.source {
            Source::User(n) => Some(n),
            // The edit buffer belongs to the slot the unit is on.
            Source::EditBuffer => self.unit_slot,
            _ => None,
        }
    }
}
