// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — file dialog address bar
// Copyright (C) 2026 Micca Dev
//
// Editing the file dialog's address as text, going to the typed place and completing folder
// names with Tab.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use super::{After, Completion, FileDialog, Focus, Msg};
use crate::file_dialog::fs::Entry;
use crate::file_dialog::names::{self, Loc};

impl FileDialog {
    /// Turns the bar into a text field with the path selected. A click on its empty part, Ctrl+L
    /// and F4 all do this.
    pub fn edit_address(&mut self) {
        self.address = Some(self.loc.text());
        self.focus = Focus::Address;
        self.focus_request = Some(Focus::Address);
        self.completion = None;
    }

    /// Goes to the folder typed in the address bar, or picks the file typed.
    pub fn submit_address(&mut self) {
        let Some(text) = self.address.clone() else { return };
        match names::parse_typed(&text, &self.loc) {
            None => self.address = None,
            Some(Loc::ThisPc) => self.navigate(Loc::ThisPc),
            Some(to) => self.go(to, After::Typed, true),
        }
    }

    /// Leaves the address field without going anywhere, bringing back the path segments.
    pub fn cancel_address(&mut self) {
        self.address = None;
        self.completion = None;
        self.focus = Focus::List;
        self.focus_request = Some(Focus::List);
    }

    /// Completes the folder name being typed. Another Tab shows the next match.
    pub fn complete(&mut self) {
        let Some(text) = self.address.clone() else { return };
        if let Some(c) = &mut self.completion
            && c.shown == text
            && !c.matches.is_empty()
        {
            c.index = (c.index + 1) % c.matches.len();
            c.shown = format!("{}{}", c.head, c.matches[c.index]);
            self.address = Some(c.shown.clone());
            return;
        }
        let cut = text.rfind(['\\', '/']).map_or(0, |i| i + 1);
        let (head, prefix) = (text[..cut].to_owned(), text[cut..].to_owned());
        let dir = if head.is_empty() { Some(self.loc.clone()) } else { names::parse_typed(&head, &self.loc) };
        let Some(Loc::Dir(dir)) = dir else { return };
        self.seq += 1;
        let seq = self.seq;
        self.completion =
            Some(Completion { seq, waiting: true, head, prefix, matches: Vec::new(), index: 0, shown: text });
        let (fs, tx) = (self.fs.clone(), self.tx.clone());
        std::thread::Builder::new()
            .name("stompdeck-file-complete".into())
            .spawn(move || {
                let _ = tx.send(Msg::Completion { seq, result: fs.list(&dir) });
            })
            .ok();
    }

    /// Fills in the first matching folder when a listing for Tab completion arrives. Old requests
    /// and those overtaken by typing are ignored.
    pub(super) fn completed(&mut self, seq: u64, result: Result<Vec<Entry>, String>) {
        let Some(c) = self.completion.as_mut().filter(|c| c.seq == seq) else { return };
        c.waiting = false;
        // Text typed in the meantime makes the completion stale.
        if self.address.as_deref() != Some(c.shown.as_str()) {
            self.completion = None;
            return;
        }
        let low = c.prefix.to_lowercase();
        let mut m: Vec<String> = result
            .unwrap_or_default()
            .into_iter()
            .filter(|e| e.is_dir && !e.hidden && e.name.to_lowercase().starts_with(&low))
            .map(|e| e.name)
            .collect();
        m.sort_by(|a, b| names::natural_cmp(a, b));
        if m.is_empty() {
            self.completion = None;
            return;
        }
        c.matches = m;
        c.index = 0;
        c.shown = format!("{}{}", c.head, c.matches[0]);
        self.address = Some(c.shown.clone());
    }
}
