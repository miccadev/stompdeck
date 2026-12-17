// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — file dialog keyboard
// Copyright (C) 2026 Micca Dev
//
// The file dialog's keys, from moving through the list and type-ahead to the shortcuts and what
// Esc and Enter do in each part of the dialog.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use super::{FileDialog, Focus, Key, PAGE, TYPE_AHEAD_RESET};
use crate::file_dialog::names::Loc;

impl FileDialog {
    fn move_selection(&mut self, to: impl Fn(Option<usize>, usize) -> usize) {
        let names: Vec<String> =
            self.rows().into_iter().filter(|e| self.selectable(e)).map(|e| e.name.clone()).collect();
        if names.is_empty() {
            return;
        }
        let at = self.selected.as_ref().and_then(|s| names.iter().position(|n| n.eq_ignore_ascii_case(s)));
        let i = to(at, names.len()).min(names.len() - 1);
        self.select(&names[i].clone());
        self.scroll_to_selected = true;
    }

    fn type_ahead(&mut self, c: char, now: f64) {
        if now - self.type_ahead_at > TYPE_AHEAD_RESET {
            self.type_ahead.clear();
        }
        self.type_ahead_at = now;
        self.type_ahead.push(c);
        let low = self.type_ahead.to_lowercase();
        let names: Vec<String> =
            self.rows().into_iter().filter(|e| self.selectable(e)).map(|e| e.name.clone()).collect();
        let first = names.iter().find(|n| n.to_lowercase().starts_with(&low)).cloned();
        let pick = first.or_else(|| {
            // The same letter again moves on to the next name that starts with it.
            let mut chars = low.chars();
            let one = chars.next()?;
            if !chars.all(|x| x == one) {
                return None;
            }
            let starts: Vec<&String> = names.iter().filter(|n| n.to_lowercase().starts_with(one)).collect();
            let at =
                self.selected.as_ref().and_then(|s| starts.iter().position(|n| n.eq_ignore_ascii_case(s)));
            starts.get(at.map_or(0, |i| (i + 1) % starts.len())).map(|s| (*s).clone())
        });
        if let Some(n) = pick {
            self.select(&n);
            self.scroll_to_selected = true;
        }
    }

    /// Handles one key. `now` is in seconds and times the type-ahead.
    pub fn key(&mut self, k: Key, now: f64) {
        if self.replace.is_some() {
            match k {
                Key::Esc => self.answer_replace(false),
                Key::Enter => self.answer_replace(true),
                _ => {}
            }
            return;
        }
        let f = self.focus;
        match k {
            Key::Esc => match f {
                Focus::Rename => self.cancel_rename(),
                Focus::Address if self.address.is_some() => self.cancel_address(),
                Focus::Search if !self.search.is_empty() => self.search.clear(),
                Focus::Search => {
                    self.focus = Focus::List;
                    self.focus_request = Some(Focus::List);
                }
                _ => self.cancel(),
            },
            Key::Enter => match f {
                Focus::Rename => self.commit_rename(),
                Focus::Address => self.submit_address(),
                Focus::Search => {
                    self.focus = Focus::List;
                    self.focus_request = Some(Focus::List);
                    if self.selected.is_none() {
                        self.move_selection(|_, _| 0);
                    }
                }
                Focus::List => match self.selected_entry().cloned() {
                    Some(e) if e.is_dir => self.navigate(Loc::Dir(e.path)),
                    _ => self.commit(),
                },
                Focus::Name => self.commit(),
            },
            Key::Up | Key::Down | Key::Home | Key::End | Key::PageUp | Key::PageDown
                if matches!(f, Focus::List | Focus::Name) =>
            {
                self.move_selection(|at, n| match (k, at) {
                    (Key::Down, Some(i)) => i + 1,
                    (Key::Up, Some(i)) => i.saturating_sub(1),
                    (Key::PageDown, Some(i)) => i + PAGE,
                    (Key::PageUp, Some(i)) => i.saturating_sub(PAGE),
                    (Key::End, _) => n - 1,
                    _ => 0,
                });
            }
            Key::Backspace if f == Focus::List => self.up(),
            Key::AltUp if f != Focus::Rename => self.up(),
            Key::AltLeft if f != Focus::Rename => self.back(),
            Key::AltRight if f != Focus::Rename => self.forward(),
            Key::CtrlL | Key::F4 if f != Focus::Rename => self.edit_address(),
            Key::CtrlF if f != Focus::Rename => {
                self.focus = Focus::Search;
                self.focus_request = Some(Focus::Search);
            }
            Key::F2 if f == Focus::List => self.start_rename(),
            Key::CtrlShiftN if f != Focus::Rename => self.new_folder(),
            Key::Tab if f == Focus::Address => self.complete(),
            Key::Char(c) if f == Focus::List && !c.is_control() => self.type_ahead(c, now),
            // Del deletes nothing in this dialog, and other keys belong to the focused field.
            _ => {}
        }
    }
}
