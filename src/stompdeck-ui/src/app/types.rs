// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — state types of the editor
// Copyright (C) 2026 Micca Dev
//
// The plain data the editor keeps, from console lines and library slots to the actions the UI
// queues for the end of a frame and the jobs that run over several frames.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui;
use stompdeck_core::model::DevicePreset;

use super::SLOTS;
use crate::doc::Source;
use crate::theme::p;

/// The kind of a console line. It covers raw bytes sent or received, link events, messages from
/// the unit and the editor's own info, warnings and errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Tx,
    Rx,
    Link,
    Msg,
    Info,
    Warn,
    Error,
}

impl Dir {
    /// The short tag shown before the line and written to the log file.
    pub fn tag(self) -> &'static str {
        match self {
            Dir::Tx => "TX",
            Dir::Rx => "RX",
            Dir::Link => "LNK",
            Dir::Msg => "MSG",
            Dir::Info => "INF",
            Dir::Warn => "WRN",
            Dir::Error => "ERR",
        }
    }
    /// The tag's colour in the console.
    pub fn color(self) -> egui::Color32 {
        let t = p();
        match self {
            Dir::Tx => t.tag_tx,
            Dir::Rx => t.tag_rx,
            Dir::Link => t.tag_lnk,
            Dir::Msg => t.tag_msg,
            Dir::Info => t.tag_inf,
            Dir::Warn => t.tag_wrn,
            Dir::Error => t.tag_err,
        }
    }
}

/// One console line.
pub struct LogLine {
    /// App time in seconds, shown with [`clock`].
    pub t: f64,
    /// Its kind.
    pub dir: Dir,
    /// The text, on one line.
    pub text: String,
}

/// The console at the bottom of the window, with its view state and the log file.
pub struct ConsoleState {
    /// The lines kept in memory, oldest first, up to `MAX_LOG`.
    pub lines: VecDeque<LogLine>,
    /// Show raw TX and RX lines. Off by default.
    pub raw: bool,
    /// Copy of `raw` for the comm thread, which reports raw bytes only while it is set.
    pub raw_tap: Arc<AtomicBool>,
    /// Show the LNK lines.
    pub link: bool,
    /// The console is expanded. Otherwise only its bar shows.
    pub open: bool,
    /// Height when expanded, in points.
    pub height: f32,
    /// Index of the selected line in `lines`.
    pub selected: Option<usize>,
    /// Time of the last ERR line, which makes the collapsed bar's tag flash.
    pub last_error_at: f64,
    /// The buffered log file, flushed once per frame and on every error line. `None` in tests.
    pub file: Option<std::io::BufWriter<std::fs::File>>,
    /// Lines were written to the file since its last flush.
    pub file_dirty: bool,
}

impl ConsoleState {
    /// A closed, empty console writing to `file` if the log file could be opened.
    pub fn new(file: Option<std::io::BufWriter<std::fs::File>>) -> Self {
        Self {
            lines: VecDeque::new(),
            raw: false,
            raw_tap: Arc::new(AtomicBool::new(false)),
            link: false,
            open: false,
            height: 220.0,
            selected: None,
            last_error_at: -10.0,
            file,
            file_dirty: false,
        }
    }

    /// Turns the raw TX and RX lines on or off, for the comm thread too.
    pub fn set_raw(&mut self, on: bool) {
        self.raw = on;
        self.raw_tap.store(on, Ordering::Relaxed);
    }

    /// Writes buffered log lines to the file.
    pub fn flush_file(&mut self) {
        if self.file_dirty
            && let Some(f) = &mut self.file
        {
            use std::io::Write;
            let _ = f.flush();
        }
        self.file_dirty = false;
    }
}

/// Formats app time as `HH:MM:SS.mmm`.
pub fn clock(t: f64) -> String {
    let ms = (t * 1000.0) as u64;
    format!("{:02}:{:02}:{:02}.{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

/// What the library knows about one bank slot.
#[derive(Debug, Clone, Default)]
pub struct SlotState {
    /// The preset's name, as listed.
    pub name: Option<String>,
    /// The preset as last read from the unit or loaded from the saved copy.
    pub preset: Option<DevicePreset>,
    /// Why the last read failed, for the log and the library row.
    pub error: Option<String>,
    /// A read of the slot was asked for since the app started.
    pub requested: bool,
    /// `preset` is known to equal the unit's, because it was read or the saved copy was checked.
    /// An unchecked saved copy is shown, but never used where it must match the unit, such as in a
    /// backup.
    pub fresh: bool,
    /// The saved copy is being checked against the unit's `FACTMODIFY` counter.
    pub checking: bool,
}

impl SlotState {
    /// A slot showing `p`, not yet confirmed against the unit.
    pub fn from_preset(p: DevicePreset) -> Self {
        SlotState { name: p.name().map(str::to_owned), preset: Some(p), ..Default::default() }
    }

    /// The slot has been read or checked, or its read failed.
    pub fn done(&self) -> bool {
        (self.preset.is_some() && self.fresh) || self.error.is_some()
    }

    /// The library has something to show for this slot, a preset or a read error.
    pub fn known(&self) -> bool {
        self.preset.is_some() || self.error.is_some()
    }

    /// The preset, only when it is known to equal the unit's.
    pub fn confirmed(&self) -> Option<&DevicePreset> {
        self.preset.as_ref().filter(|_| self.fresh)
    }
}

/// The library tabs for the unit's user bank, the factory bank and files on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibTab {
    Device,
    Factory,
    Files,
}

/// Filters of the library lists.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LibFilter {
    /// Shows presets that use this amp model.
    pub amp: Option<String>,
    /// Shows presets where this catalogue block is on.
    pub effect: Option<String>,
    /// Only presets with edits not stored or saved.
    pub edited: bool,
}

/// A preset or bank file in the Files tab.
#[derive(Debug, Clone)]
pub struct FileEntry {
    /// Where it is.
    pub path: PathBuf,
    /// File name as listed.
    pub name: String,
    /// A `.rp360b` bank rather than a `.rp360p` preset.
    pub is_bank: bool,
}

/// The library panel on the left, with both banks, the file list and the list state.
pub struct Library {
    /// The tab shown.
    pub tab: LibTab,
    /// Search text, which filters every tab.
    pub search: String,
    /// Filters of the lists.
    pub filter: LibFilter,
    /// The unit's user bank, one entry per slot.
    pub user: Vec<SlotState>,
    /// The factory bank, one entry per slot.
    pub factory: Vec<SlotState>,
    /// The factory bank has been asked for on this connection.
    pub factory_requested: bool,
    /// "Read all user presets again" is running and the header shows its progress. Checks of the
    /// saved copy show none, as they change only the rows that differ.
    pub reading_all: bool,
    /// Folder the Files tab lists.
    pub files_dir: PathBuf,
    /// Preset and bank files in `files_dir`.
    pub files: Vec<FileEntry>,
    /// `files` is up to date with the folder.
    pub files_scanned: bool,
    /// The window had the focus last frame. Getting it back rescans the folder, since files may
    /// have changed outside the app.
    pub had_focus: bool,
    /// Expanded `.rp360b` files with their presets.
    pub expanded: Vec<(PathBuf, Vec<DevicePreset>)>,
    /// Slot of the row being flashed, and when the flash started.
    pub flash: Option<(usize, f64)>,
    /// Scrolls the Device list to this slot once.
    pub scroll_to: Option<usize>,
    /// Puts the keyboard focus into the search field once.
    pub focus_search: bool,
    /// Keyboard cursor in the Device tab.
    pub cursor: Option<usize>,
    /// Summaries shown per slot. Each entry checks itself against its slot's preset.
    pub summaries: crate::panels::library::SummaryCache,
}

impl Library {
    /// An empty library on the Device tab, with the Files tab listing `files_dir`.
    pub fn new(files_dir: PathBuf) -> Self {
        Self {
            tab: LibTab::Device,
            search: String::new(),
            filter: LibFilter::default(),
            user: vec![SlotState::default(); SLOTS],
            factory: vec![SlotState::default(); SLOTS],
            factory_requested: false,
            reading_all: false,
            files_dir,
            files: Vec::new(),
            files_scanned: false,
            had_focus: false,
            expanded: Vec::new(),
            flash: None,
            scroll_to: None,
            focus_search: false,
            cursor: None,
            summaries: Default::default(),
        }
    }

    /// The slots of `bank`, which is "user" or "factory" as `link::bank_slot` returns it.
    pub(super) fn bank_mut(&mut self, bank: &str) -> &mut [SlotState] {
        if bank == "user" { &mut self.user } else { &mut self.factory }
    }

    /// Forgets every user slot.
    pub(super) fn clear_user(&mut self) {
        self.user.fill(SlotState::default());
    }

    /// Forgets every factory slot.
    pub(super) fn clear_factory(&mut self) {
        self.factory.fill(SlotState::default());
    }
}

/// The kind of a notice, which sets its colour and icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Success,
    Error,
    Warn,
    Info,
}

/// A notice in the corner of the window.
#[derive(Debug, Clone)]
pub struct Toast {
    /// Its kind.
    pub kind: ToastKind,
    /// The short first line.
    pub title: String,
    /// What happened, in plain words.
    pub body: String,
    /// Label and action of the notice's button.
    pub action: Option<(String, Action)>,
    /// App time it was shown. It fades after a while.
    pub created: f64,
    /// Unique per notice, for egui ids.
    pub id: u64,
}

/// The floating model picker. A click auditions the model on the unit, and every change is one
/// undo step so that Cancel can put the original back.
#[derive(Debug, Clone, Default)]
pub struct PickerState {
    /// Key of the chain slot being changed.
    pub slot_key: String,
    /// Catalogue block name the strip is locked to, or "cabinet" for the cabinet picker.
    pub block: String,
    /// This is the cabinet picker rather than a model picker.
    pub cabinet: bool,
    /// Search text in the picker.
    pub search: String,
    /// Sub-category shown, if one is chosen.
    pub sub: Option<String>,
    /// The selected card, as a wire name or cabinet index.
    pub chosen: Option<String>,
    /// App time the picker opened, for its fade-in.
    pub opened_at: f64,
    /// What the slot held when the picker opened, as a wire name or cabinet index.
    pub orig: Option<String>,
    /// The amp's cabinet when the picker opened.
    pub orig_cab: Option<i64>,
    /// Undo depth right after the picker's last applied change.
    pub step_depth: Option<usize>,
    /// How many undo steps its changes took. More than one only if other edits came between.
    pub steps: usize,
    /// Controller links that auditioned models cleared, as controller and parameter.
    pub unlinked: Vec<(String, String)>,
    /// Scroll offset of the strip.
    pub scroll: f32,
    /// Scroll the chosen card into view on the next frame.
    pub reveal: bool,
    /// Top-left corner of the floating window. A picker that replaces this one keeps it.
    pub pos: Option<egui::Pos2>,
    /// Docked under the pedalboard rather than floating.
    pub docked: bool,
}

impl PickerState {
    /// Settings key for this kind of picker, which remembers its own place and dock state.
    pub fn kind(&self) -> &'static str {
        if self.cabinet {
            "cab"
        } else if self.block == "amp" {
            "amp"
        } else {
            "pedal"
        }
    }
}

/// The modal dialog that is open. Only one is open at a time.
#[derive(Debug, Clone)]
pub enum Dialog {
    About,
    Store {
        name: String,
        slot: usize,
    },
    Rename {
        name: String,
    },
    Backup {
        path: String,
        started: bool,
    },
    /// Restores user slots from the `.rp360b` file in `EditorApp::restore_src`.
    Restore {
        confirmed: bool,
    },
    /// The unit stopped answering.
    ConnectionLost,
    DeviceNotReady(String),
    /// A newer version is out. Shows its release notes and the download choices.
    Update,
}

/// Where a block switch was clicked, for the trace log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToggleFrom {
    /// Footswitch or LED of a pedal on the pedalboard.
    Board,
    /// The pedal's context menu on the pedalboard.
    BoardMenu,
    /// The editor header's ON button.
    Editor,
    /// The footswitch or LED of the large pedal in the editor.
    EditorPedal,
    /// The lever on the amp stage.
    Stage,
    /// A footswitch cap in the controllers panel.
    Controllers,
    /// Space on the selected block.
    Keyboard,
    #[cfg(test)]
    Test,
}

impl ToggleFrom {
    /// Where the switch was used, for the trace log.
    pub fn name(self) -> &'static str {
        match self {
            ToggleFrom::Board => "pedalboard",
            ToggleFrom::BoardMenu => "pedal menu",
            ToggleFrom::Editor => "editor's ON button",
            ToggleFrom::EditorPedal => "editor's pedal",
            ToggleFrom::Stage => "amp stage",
            ToggleFrom::Controllers => "controllers panel",
            ToggleFrom::Keyboard => "keyboard",
            #[cfg(test)]
            ToggleFrom::Test => "test",
        }
    }
}

/// What the UI asks for in a frame. Actions are queued with
/// [`EditorApp::act`](super::EditorApp::act) and run in order at the end of the frame.
#[derive(Debug, Clone)]
pub enum Action {
    Connect,
    Disconnect,
    WorkOffline,
    /// Opens a preset in the editor, and a bank slot on the unit too. It never asks first. Edits
    /// to a preset from a file stay in memory. Unstored edits on the unit are left behind, as when
    /// the user changes preset on the unit itself.
    Open(Source),
    /// "Load to device" opens the preset and puts it into the unit's edit buffer without storing
    /// it.
    LoadToUnit(Source),
    /// Renames a library row by opening it and asking for the name.
    RenameRow {
        src: Source,
        name: String,
    },
    Undo,
    Redo,
    SelectBlock(usize),
    /// Switches block `key` on or off. `ToggleFrom` tells the trace log where the click was.
    ToggleBlock(String, ToggleFrom),
    Reorder(usize, usize),
    SetParam {
        key: String,
        param: String,
        value: i64,
        begin: bool,
    },
    SetLevel {
        value: i64,
        begin: bool,
    },
    Assign {
        ctrl: String,
        link: Option<String>,
    },
    CtrlField {
        ctrl: String,
        field: String,
        value: i64,
        begin: bool,
    },
    /// Auditions the picker item with this id.
    PickerApply(String),
    /// Closes the picker and keeps the change.
    PickerUse,
    /// Closes the picker and puts back what the slot held when it opened.
    PickerCancel,
    ResetBlock(String),
    CopyPreset,
    PastePreset,
    /// Writes a preset to a `.rp360p` file. `what` is a library row with its edits, or `None`
    /// for the open preset as in Save as.
    SaveFile {
        path: String,
        what: Option<Source>,
    },
    /// Saves the open preset's file, which may be a whole `.rp360b` bank.
    SaveInPlace,
    OpenPath(String),
    StartBackup(String),
    StartRestore,
    ShowConsole,
}

impl Action {
    /// The action's variant name for log lines, such as `StartBackup`, without its data.
    pub fn name(&self) -> String {
        let debug = format!("{self:?}");
        debug.split(|c: char| !c.is_alphanumeric()).next().unwrap_or_default().to_owned()
    }
}

/// A "Backup all" in progress, reading user slots 0 to 98.
pub struct BackupJob {
    /// The backup file.
    pub path: String,
}

/// A "Restore all" in progress, sending one `ssc banks/user {"<n>": preset}` at a time. That writes
/// slot `n` and leaves the other slots and the edit buffer alone. The unit refuses an `ssc` on the
/// slot's own path.
pub struct RestoreJob {
    /// Slots still to write, in order.
    pub queue: VecDeque<(usize, DevicePreset)>,
    /// Slots to write in all.
    pub total: usize,
    /// Slots written.
    pub done: usize,
    /// Slots the unit did not accept.
    pub failed: Vec<usize>,
    /// The slot being written.
    pub current: Option<usize>,
}

/// Tap tempo state.
#[derive(Default)]
pub struct TapState {
    /// App times of the last taps, at most five.
    pub taps: Vec<f64>,
    /// Tempo from the last taps.
    pub bpm: Option<f64>,
}

/// A drag on the pedalboard that reorders the chain.
#[derive(Debug, Clone, Copy)]
pub struct BoardDrag {
    /// Chain index of the item being dragged.
    pub from: usize,
}
