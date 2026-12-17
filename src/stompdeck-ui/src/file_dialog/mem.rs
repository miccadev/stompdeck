// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — a file system held in memory
// Copyright (C) 2026 Micca Dev
//
// A `FileSystem` held in memory, so tests and the screenshot mode never touch the real disk. It
// is built only for tests and with the `dev-tools` feature.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::SystemTime;

use super::fs::{Entry, FileSystem, Places};

/// One item of a [`MemFs`].
#[derive(Debug, Clone, Default)]
struct Node {
    is_dir: bool,
    size: u64,
    /// Change date as year, month, day, hour and minute. Gives both the shown text and the sort
    /// time.
    modified: Option<(u16, u8, u8, u8, u8)>,
    hidden: bool,
    /// Target folder when this item is a shortcut.
    link_to: Option<PathBuf>,
    /// Reading this folder fails with this message.
    error: Option<String>,
}

/// A file system held in memory, with case-insensitive Windows paths. Folders can be made
/// unreadable, or slow until a test opens the gate.
#[derive(Default)]
pub struct MemFs {
    nodes: Mutex<BTreeMap<String, (PathBuf, Node)>>,
    places: Mutex<Places>,
    /// `list` waits while this is false, like a slow drive.
    gate: Arc<(Mutex<bool>, Condvar)>,
    /// Folders whose listing waits for the gate.
    slow: Mutex<Vec<String>>,
}

fn key(p: &Path) -> String {
    let s = p.to_string_lossy().replace('/', "\\");
    let s = s.trim_end_matches('\\');
    // A drive root keeps its backslash, because `C:` alone means the current folder on C.
    let s = if s.len() == 2 && s.ends_with(':') { format!("{s}\\") } else { s.to_owned() };
    s.to_lowercase()
}

impl MemFs {
    /// An empty file system where nothing is slow.
    pub fn new() -> Self {
        let fs = Self::default();
        *fs.gate.0.lock().unwrap_or_else(|e| e.into_inner()) = true;
        fs
    }

    fn insert(&self, path: &Path, node: Node) {
        let mut nodes = self.nodes.lock().unwrap_or_else(|e| e.into_inner());
        // Every parent is a folder.
        let mut parent = path.parent();
        while let Some(p) = parent {
            if p.as_os_str().is_empty() {
                break;
            }
            nodes
                .entry(key(p))
                .or_insert_with(|| (p.to_path_buf(), Node { is_dir: true, ..Default::default() }));
            parent = p.parent();
        }
        nodes.insert(key(path), (path.to_path_buf(), node));
    }

    /// Adds a folder and its parents.
    pub fn dir(&self, path: impl AsRef<Path>) -> &Self {
        self.insert(path.as_ref(), Node { is_dir: true, ..Default::default() });
        self
    }

    /// Adds a file of `size` bytes, modified at `at` as year, month, day, hour and minute.
    #[cfg(any(test, feature = "dev-tools"))]
    pub fn file(&self, path: impl AsRef<Path>, size: u64, at: (u16, u8, u8, u8, u8)) -> &Self {
        self.insert(path.as_ref(), Node { size, modified: Some(at), ..Default::default() });
        self
    }

    /// Adds a folder modified at `at`.
    #[cfg(any(test, feature = "dev-tools"))]
    pub fn dir_at(&self, path: impl AsRef<Path>, at: (u16, u8, u8, u8, u8)) -> &Self {
        self.insert(path.as_ref(), Node { is_dir: true, modified: Some(at), ..Default::default() });
        self
    }

    /// Adds a hidden file.
    #[cfg(any(test, feature = "dev-tools"))]
    pub fn hidden_file(&self, path: impl AsRef<Path>) -> &Self {
        self.insert(path.as_ref(), Node { hidden: true, size: 1, ..Default::default() });
        self
    }

    /// Adds a shortcut `path`, ending in `.lnk`, to folder `target`.
    #[cfg(test)]
    pub fn link(&self, path: impl AsRef<Path>, target: impl AsRef<Path>) -> &Self {
        self.insert(
            path.as_ref(),
            Node { size: 1, link_to: Some(target.as_ref().to_path_buf()), ..Default::default() },
        );
        self
    }

    /// Adds a folder whose listing fails with `message`.
    #[cfg(test)]
    pub fn unreadable(&self, path: impl AsRef<Path>, message: &str) -> &Self {
        self.insert(
            path.as_ref(),
            Node { is_dir: true, error: Some(message.to_owned()), ..Default::default() },
        );
        self
    }

    /// Sets the places the sidebar shows.
    #[cfg(any(test, feature = "dev-tools"))]
    pub fn set_places(&self, places: Places) -> &Self {
        *self.places.lock().unwrap_or_else(|e| e.into_inner()) = places;
        self
    }

    /// Listing `dir` waits until [`Self::open_gate`].
    #[cfg(test)]
    pub fn slow(&self, dir: impl AsRef<Path>) -> &Self {
        self.slow.lock().unwrap_or_else(|e| e.into_inner()).push(key(dir.as_ref()));
        *self.gate.0.lock().unwrap_or_else(|e| e.into_inner()) = false;
        self
    }

    /// Lets the listings held by [`Self::slow`] finish.
    #[cfg(test)]
    pub fn open_gate(&self) {
        *self.gate.0.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.gate.1.notify_all();
    }

    fn node(&self, p: &Path) -> Option<Node> {
        self.nodes.lock().unwrap_or_else(|e| e.into_inner()).get(&key(p)).map(|(_, n)| n.clone())
    }

    fn time_text(t: (u16, u8, u8, u8, u8)) -> String {
        format!("{:02}.{:02}.{:04} {:02}:{:02}", t.2, t.1, t.0, t.3, t.4)
    }

    /// A stable `SystemTime` for a shown date, used only for sorting.
    fn time(t: (u16, u8, u8, u8, u8)) -> SystemTime {
        let mins = ((((u64::from(t.0) * 12 + u64::from(t.1)) * 31 + u64::from(t.2)) * 24 + u64::from(t.3))
            * 60)
            + u64::from(t.4);
        SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(mins * 60)
    }
}

impl FileSystem for MemFs {
    fn list(&self, dir: &Path) -> Result<Vec<Entry>, String> {
        let k = key(dir);
        if self.slow.lock().unwrap_or_else(|e| e.into_inner()).contains(&k) {
            let (lock, cv) = &*self.gate;
            let mut open = lock.lock().unwrap_or_else(|e| e.into_inner());
            while !*open {
                open = cv.wait(open).unwrap_or_else(|e| e.into_inner());
            }
        }
        match self.node(dir) {
            None => return Err(format!("“{}” was not found.", dir.display())),
            Some(n) if !n.is_dir => return Err(format!("“{}” is not a folder.", dir.display())),
            Some(Node { error: Some(e), .. }) => return Err(e),
            Some(_) => {}
        }
        let nodes = self.nodes.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::new();
        for (path, n) in nodes.values() {
            if path.parent().map(key).as_deref() != Some(k.as_str()) || key(path) == k {
                continue;
            }
            let name = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let (name, target, is_dir) = match &n.link_to {
                Some(t) => (name.trim_end_matches(".lnk").to_owned(), t.clone(), true),
                None => (name, path.clone(), n.is_dir),
            };
            out.push(Entry {
                name,
                path: target,
                is_dir,
                size: (!is_dir).then_some(n.size),
                modified: n.modified.map(Self::time),
                modified_text: n.modified.map(Self::time_text).unwrap_or_default(),
                hidden: n.hidden,
                link: n.link_to.is_some(),
            });
        }
        Ok(out)
    }

    fn places(&self) -> Places {
        self.places.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn is_dir(&self, p: &Path) -> bool {
        self.node(p).is_some_and(|n| n.is_dir)
    }

    fn is_file(&self, p: &Path) -> bool {
        self.node(p).is_some_and(|n| !n.is_dir)
    }

    fn create_dir(&self, p: &Path) -> Result<(), String> {
        if self.node(p).is_some() {
            return Err(format!("“{}” already exists.", p.file_name().unwrap_or_default().to_string_lossy()));
        }
        if !p.parent().is_some_and(|d| self.is_dir(d)) {
            return Err("The folder it belongs in does not exist.".into());
        }
        self.dir(p);
        Ok(())
    }

    fn create_dir_all(&self, p: &Path) -> Result<(), String> {
        self.dir(p);
        Ok(())
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<(), String> {
        let mut nodes = self.nodes.lock().unwrap_or_else(|e| e.into_inner());
        let (fk, tk) = (key(from), key(to));
        if fk != tk && nodes.contains_key(&tk) {
            return Err(format!(
                "“{}” already exists.",
                to.file_name().unwrap_or_default().to_string_lossy()
            ));
        }
        // The item and, for a folder, everything inside it.
        let moved: Vec<String> =
            nodes.keys().filter(|k| **k == fk || k.starts_with(&format!("{fk}\\"))).cloned().collect();
        if moved.is_empty() {
            return Err(format!("“{}” was not found.", from.display()));
        }
        for k in moved {
            if let Some((p, n)) = nodes.remove(&k) {
                let rest = p.strip_prefix(from).map(Path::to_path_buf).unwrap_or_default();
                let np = if rest.as_os_str().is_empty() { to.to_path_buf() } else { to.join(rest) };
                nodes.insert(key(&np), (np, n));
            }
        }
        Ok(())
    }
}
