// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — what the file dialog knows and does
// Copyright (C) 2026 Micca Dev
//
// The dialog's state without any drawing. It keeps the place and history, reads listings off the
// UI thread, and applies sorting, filters, search, selection and the Save rules. The `view` module
// draws it and feeds it input.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! The file dialog's state and behaviour, without drawing.

mod address;
mod commit;
mod keys;

use super::fs::{Entry, FileSystem, Place, PlaceIcon, Places};
use super::names::{self, Loc};
use super::{Filter, Mode, Outcome, Purpose};
use std::cmp::Ordering;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// A column of the list. Clicking its header sorts by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Name,
    Modified,
    Type,
    Size,
}

/// Which part of the dialog takes the keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    List,
    Name,
    Address,
    Search,
    Rename,
}

/// The keys the dialog handles, as the view reads them from the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Enter,
    Backspace,
    AltUp,
    AltLeft,
    AltRight,
    CtrlL,
    F4,
    CtrlF,
    F2,
    CtrlShiftN,
    Esc,
    Delete,
    Tab,
    Char(char),
}

/// Inline rename of an item, or the name of a new folder when `from` is `None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rename {
    /// The item being renamed, or `None` for a new folder.
    pub from: Option<String>,
    /// The name typed so far.
    pub text: String,
}

/// What to do when a listing arrives.
#[derive(Debug, Clone, PartialEq, Eq)]
enum After {
    /// Go there. `history` keeps the old place for Back, and `select` picks a row afterwards, as
    /// when Up selects the folder it came from.
    Navigate { history: bool, select: Option<String> },
    /// The start folder, or `fallback` if it cannot be read.
    Start { fallback: Option<Loc> },
    /// A path typed into the address bar, to go to if it exists.
    Typed,
    /// A name typed with a folder in front. Go to the folder, then take the name.
    Pick(String),
    /// The same folder read again, then select this name.
    Refresh { select: Option<String> },
}

struct Pending {
    seq: u64,
    after: After,
    started: Instant,
}

enum Msg {
    Listed { seq: u64, loc: Loc, exists: bool, result: Result<Vec<Entry>, String> },
    IsFile { seq: u64, path: PathBuf },
    Places(Places),
    Completion { seq: u64, result: Result<Vec<Entry>, String> },
}

/// Tab completion in the address bar. Holds the folder part typed, the matching folder names, the
/// one shown and the text it produced, so that another Tab on that text shows the next.
struct Completion {
    seq: u64,
    /// The folder is still being read.
    waiting: bool,
    head: String,
    prefix: String,
    matches: Vec<String>,
    index: usize,
    shown: String,
}

/// Type-ahead resets after this pause.
const TYPE_AHEAD_RESET: f64 = 1.0;
/// Rows a page key moves.
const PAGE: usize = 10;

/// The file dialog for one action.
pub struct FileDialog {
    /// What the dialog is for, which sets its mode, filters and title.
    pub purpose: Purpose,
    fs: Arc<dyn FileSystem>,
    /// The open folder, or This PC.
    pub loc: Loc,
    back: Vec<Loc>,
    fwd: Vec<Loc>,
    /// The open folder's items, without hidden ones.
    entries: Vec<Entry>,
    /// Why the open folder or the last action failed, shown in the amber line.
    pub error: Option<String>,
    pending: Option<Pending>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    seq: u64,
    /// Sort column.
    pub sort: Column,
    /// Sort direction.
    pub ascending: bool,
    /// Index into the purpose's filters.
    pub filter: usize,
    /// Search box text. Only names that contain it are shown.
    pub search: String,
    /// Name of the selected row in the open folder.
    pub selected: Option<String>,
    /// The file name field.
    pub name: String,
    /// Problem with the typed name, shown in red under the name field.
    pub name_error: Option<String>,
    /// The address bar's text while it is edited. `None` shows the path segments.
    pub address: Option<String>,
    /// Inline rename or New folder in progress.
    pub rename: Option<Rename>,
    /// The file the Replace question is open for.
    pub replace: Option<PathBuf>,
    /// The sidebar's entry for the default folder for files.
    pub default_place: Place,
    /// The known folders in the sidebar.
    pub known: Vec<Place>,
    /// The drives under This PC in the sidebar.
    pub drives: Vec<Place>,
    places_loaded: bool,
    /// Folders used last for the sidebar, newest first.
    pub recent: Vec<PathBuf>,
    /// Window size in points. The view resizes it, and it is remembered per action.
    pub size: [f32; 2],
    /// The part that has keyboard focus.
    pub focus: Focus,
    /// The view moves keyboard focus here next frame, selecting the text in a field.
    pub focus_request: Option<Focus>,
    /// The view scrolls the selected row into view next frame.
    pub scroll_to_selected: bool,
    type_ahead: String,
    type_ahead_at: f64,
    completion: Option<Completion>,
    /// Set when the dialog is done, with the chosen path or Cancelled.
    pub result: Option<Outcome>,
}

/// Where and how a dialog opens.
#[derive(Debug, Clone, Default)]
pub struct Opening {
    /// The folder shown first.
    pub start: PathBuf,
    /// Shown instead when `start` cannot be read.
    pub fallback: Option<PathBuf>,
    /// The file name field's text, which for Save is the proposed name.
    pub name: String,
    /// The default folder for files, shown in the sidebar as Stompdeck.
    pub default_folder: PathBuf,
    /// Folders the app's dialogs used last, newest first.
    pub recent: Vec<PathBuf>,
    /// Remembered window size.
    pub size: Option<[f32; 2]>,
}

/// Default window size.
pub const DEFAULT_SIZE: [f32; 2] = [880.0, 580.0];
/// Smallest window size.
pub const MIN_SIZE: [f32; 2] = [720.0, 460.0];
impl FileDialog {
    /// A dialog for `purpose` reading `fs`, opened as `o` says.
    pub fn new(purpose: Purpose, fs: Arc<dyn FileSystem>, o: Opening) -> Self {
        let Opening { start, fallback, name, default_folder, recent, size } = o;
        let (tx, rx) = channel();
        let mode = purpose.mode();
        let mut d = Self {
            purpose,
            fs,
            loc: Loc::Dir(start.clone()),
            back: Vec::new(),
            fwd: Vec::new(),
            entries: Vec::new(),
            error: None,
            pending: None,
            tx,
            rx,
            seq: 0,
            sort: Column::Name,
            ascending: true,
            filter: 0,
            search: String::new(),
            selected: None,
            name,
            name_error: None,
            address: None,
            rename: None,
            replace: None,
            default_place: Place {
                label: "Stompdeck".into(),
                path: default_folder,
                icon: PlaceIcon::Default,
            },
            known: Vec::new(),
            drives: Vec::new(),
            places_loaded: false,
            recent,
            size: size.map_or(DEFAULT_SIZE, |s| [s[0].max(MIN_SIZE[0]), s[1].max(MIN_SIZE[1])]),
            focus: if mode == Mode::Save { Focus::Name } else { Focus::List },
            focus_request: Some(if mode == Mode::Save { Focus::Name } else { Focus::List }),
            scroll_to_selected: false,
            type_ahead: String::new(),
            type_ahead_at: f64::NEG_INFINITY,
            completion: None,
            result: None,
        };
        let fs = d.fs.clone();
        let tx = d.tx.clone();
        std::thread::Builder::new()
            .name("stompdeck-file-places".into())
            .spawn(move || {
                let _ = tx.send(Msg::Places(fs.places()));
            })
            .ok();
        d.go(Loc::Dir(start), After::Start { fallback: fallback.map(Loc::Dir) }, false);
        d
    }

    /// Open, Save or Folder, from the purpose.
    pub fn mode(&self) -> Mode {
        self.purpose.mode()
    }

    /// The type filters of the purpose.
    pub fn filters(&self) -> &'static [Filter] {
        self.purpose.filters()
    }

    // ---- listing ------------------------------------------------------------

    /// Reads `target` off the UI thread. With `probe`, a typed path may turn out to be a file.
    fn go(&mut self, target: Loc, after: After, probe: bool) {
        self.seq += 1;
        let seq = self.seq;
        self.pending = Some(Pending { seq, after, started: Instant::now() });
        let (fs, tx) = (self.fs.clone(), self.tx.clone());
        std::thread::Builder::new()
            .name("stompdeck-file-list".into())
            .spawn(move || {
                let msg = match &target {
                    Loc::ThisPc => Msg::Listed {
                        seq,
                        exists: true,
                        result: Ok(drive_entries(&fs.places())),
                        loc: target,
                    },
                    Loc::Dir(p) if probe && !fs.is_dir(p) => {
                        if fs.is_file(p) {
                            Msg::IsFile { seq, path: p.clone() }
                        } else {
                            let result = Err(format!(
                                "Can't find “{}”. Check the spelling and try again.",
                                p.display()
                            ));
                            Msg::Listed { seq, exists: false, result, loc: target }
                        }
                    }
                    Loc::Dir(p) => Msg::Listed { seq, exists: true, result: fs.list(p), loc: target },
                };
                let _ = tx.send(msg);
            })
            .ok();
    }

    /// Takes the results that have arrived. Runs every frame, and tests call it while they wait.
    pub fn poll(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Places(p) => {
                    self.known = p.known;
                    self.drives = p.drives;
                    self.places_loaded = true;
                }
                Msg::Listed { seq, loc, exists, result } => self.listed(seq, loc, exists, result),
                Msg::IsFile { seq, path } => {
                    if self.pending.as_ref().is_some_and(|p| p.seq == seq) {
                        self.pending = None;
                        self.typed_file(path);
                    }
                }
                Msg::Completion { seq, result } => self.completed(seq, result),
            }
        }
    }

    /// How long the current listing has been running. The view shows a spinner after a moment.
    pub fn loading_for(&self) -> Option<Duration> {
        self.pending.as_ref().map(|p| p.started.elapsed())
    }

    /// Waits up to `timeout` for the listing, any completion and the places. Used by tests and
    /// screenshots on a file system held in memory. False on timeout.
    #[cfg(any(test, feature = "dev-tools"))]
    pub fn settle(&mut self, timeout: Duration) -> bool {
        let end = Instant::now() + timeout;
        loop {
            self.poll();
            if !self.busy() && self.places_loaded {
                return true;
            }
            if Instant::now() > end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Whether a listing or completion runs in the background, so frames must keep coming.
    pub fn busy(&self) -> bool {
        self.pending.is_some() || self.completion.as_ref().is_some_and(|c| c.waiting)
    }

    fn listed(&mut self, seq: u64, loc: Loc, exists: bool, result: Result<Vec<Entry>, String>) {
        let Some(p) = self.pending.take_if(|p| p.seq == seq) else { return };
        let ok = result.is_ok();
        match p.after {
            After::Start { fallback: Some(f) } if !ok && f != loc => {
                self.go(f, After::Start { fallback: None }, false);
            }
            After::Typed if !exists => {
                self.error = result.err();
            }
            After::Pick(_) if !exists => {
                self.name_error = Some(format!("The folder “{}” does not exist.", loc.text()));
            }
            After::Refresh { select } => {
                self.show_listing(loc, result);
                self.selected = select;
                self.scroll_to_selected = true;
            }
            after => {
                let history =
                    matches!(after, After::Navigate { history: true, .. } | After::Typed | After::Pick(_));
                if history && self.loc != loc {
                    let old = std::mem::replace(&mut self.loc, loc.clone());
                    self.back.push(old);
                    self.fwd.clear();
                }
                self.show_listing(loc, result);
                self.address = None;
                self.search.clear();
                match after {
                    After::Navigate { select: Some(s), .. } => {
                        self.selected = Some(s);
                        self.scroll_to_selected = true;
                    }
                    After::Pick(name) if ok && !name.is_empty() => {
                        self.name = name;
                        self.commit();
                    }
                    _ => {}
                }
            }
        }
    }

    fn show_listing(&mut self, loc: Loc, result: Result<Vec<Entry>, String>) {
        self.loc = loc;
        self.selected = None;
        self.rename = None;
        match result {
            Ok(v) => {
                self.entries = v.into_iter().filter(|e| !e.hidden).collect();
                self.error = None;
            }
            Err(e) => {
                self.entries.clear();
                self.error = Some(e);
            }
        }
    }

    // ---- navigation ---------------------------------------------------------

    /// Opens `to` and remembers the current folder for Back.
    pub fn navigate(&mut self, to: Loc) {
        self.go(to, After::Navigate { history: true, select: None }, false);
    }

    /// Whether there is a folder to go Back to.
    pub fn can_back(&self) -> bool {
        !self.back.is_empty()
    }

    /// Whether there is a folder to go Forward to.
    pub fn can_forward(&self) -> bool {
        !self.fwd.is_empty()
    }

    /// Whether the open folder has a parent. A drive's parent is This PC.
    pub fn can_up(&self) -> bool {
        self.loc.up().is_some()
    }

    /// Back to the previous folder.
    pub fn back(&mut self) {
        if let Some(to) = self.back.pop() {
            self.fwd.push(self.loc.clone());
            self.go(to, After::Navigate { history: false, select: None }, false);
        }
    }

    /// Forward again after Back.
    pub fn forward(&mut self) {
        if let Some(to) = self.fwd.pop() {
            self.back.push(self.loc.clone());
            self.go(to, After::Navigate { history: false, select: None }, false);
        }
    }

    /// Up to the parent folder, selecting the folder it came from.
    pub fn up(&mut self) {
        if let Some(to) = self.loc.up() {
            // Select the folder it came from. On This PC that is its drive's row.
            let from = match &self.loc {
                Loc::Dir(p) if p.parent().is_none() => {
                    self.drives.iter().find(|d| d.path == *p).map(|d| d.label.clone())
                }
                l => Some(l.name()),
            };
            self.go(to, After::Navigate { history: true, select: from }, false);
        }
    }

    // ---- rows ---------------------------------------------------------------

    /// The rows as shown. Hidden items and files outside the filter are left out, though Folder
    /// mode lists every file. Folders come first, then the sort column decides.
    pub fn rows(&self) -> Vec<&Entry> {
        let exts = self.filters().get(self.filter).map_or(&[][..], |f| f.exts);
        let search = self.search.trim().to_lowercase();
        let mut v: Vec<&Entry> = self
            .entries
            .iter()
            .filter(|e| {
                e.is_dir
                    || self.mode() == Mode::Folder
                    || exts.is_empty()
                    || exts.iter().any(|x| names::extension(&e.name) == *x)
            })
            .filter(|e| search.is_empty() || e.name.to_lowercase().contains(&search))
            .collect();
        v.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| self.compare(a, b)));
        v
    }

    fn compare(&self, a: &Entry, b: &Entry) -> Ordering {
        let by_name = names::natural_cmp(&a.name, &b.name);
        let o = match self.sort {
            Column::Name => by_name,
            Column::Modified => a.modified.cmp(&b.modified).then(by_name),
            Column::Type => names::type_name(&a.name, a.is_dir)
                .to_lowercase()
                .cmp(&names::type_name(&b.name, b.is_dir).to_lowercase())
                .then(by_name),
            Column::Size => a.size.cmp(&b.size).then(by_name),
        };
        if self.ascending { o } else { o.reverse() }
    }

    /// Sorts by `col` on a header click. Clicking the same column again reverses the order.
    pub fn sort_by(&mut self, col: Column) {
        if self.sort == col {
            self.ascending = !self.ascending;
        } else {
            self.sort = col;
            self.ascending = true;
        }
    }

    /// Whether the user can pick a row. Folders always can, files except in Folder mode.
    pub fn selectable(&self, e: &Entry) -> bool {
        e.is_dir || self.mode() != Mode::Folder
    }

    fn entry(&self, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.name.eq_ignore_ascii_case(name))
    }

    /// The selected row's item, if it is in the open folder.
    pub fn selected_entry(&self) -> Option<&Entry> {
        self.selected.as_deref().and_then(|n| self.entry(n))
    }

    /// Selects a row. A file's name also goes into the file name field.
    pub fn select(&mut self, name: &str) {
        let Some(e) = self.entry(name).cloned() else { return };
        if !self.selectable(&e) {
            return;
        }
        self.selected = Some(e.name.clone());
        if !e.is_dir && self.mode() != Mode::Folder {
            self.name = e.name;
            self.name_error = None;
        }
    }

    /// Opens a folder, or runs the primary action on a file, after a double-click or Enter.
    pub fn activate(&mut self, name: &str) {
        let Some(e) = self.entry(name).cloned() else { return };
        if e.is_dir {
            self.navigate(Loc::Dir(e.path));
        } else if self.mode() != Mode::Folder {
            self.select(&e.name);
            self.commit();
        }
    }
}

/// The rows of This PC, which are the drives and OneDrive.
fn drive_entries(p: &Places) -> Vec<Entry> {
    p.drives
        .iter()
        .map(|d| Entry {
            name: d.label.clone(),
            path: d.path.clone(),
            is_dir: true,
            size: None,
            modified: None,
            modified_text: String::new(),
            hidden: false,
            link: false,
        })
        .collect()
}
