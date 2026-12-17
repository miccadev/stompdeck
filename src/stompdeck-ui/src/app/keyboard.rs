// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — keyboard shortcuts and tap tempo
// Copyright (C) 2026 Micca Dev
//
// The window's keyboard shortcuts, and tap tempo, which sets the delay time of the selected
// block.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use eframe::egui::{self, Key};

use super::{Action, Dialog, EditorApp, LibTab, SLOTS, ToggleFrom};
use crate::doc::{Doc, Source, slot_param};

impl EditorApp {
    /// Handles the main window's shortcuts. The file dialog takes the keys while it is open.
    pub(super) fn shortcuts(&mut self, ctx: &egui::Context) {
        if self.file_dialog.is_some() {
            return;
        }
        let typing = ctx.memory(|m| m.focused().is_some()) && ctx.egui_wants_keyboard_input();
        let (ctrl, shift) = ctx.input(|i| (i.modifiers.command, i.modifiers.shift));
        let pressed = |k: Key| ctx.input(|i| i.key_pressed(k));
        if ctrl {
            self.zoom_keys(ctx, &pressed);
        }
        self.app_keys(ctrl, shift, &pressed);
        if typing || self.dialog.is_some() || self.unit_busy {
            return;
        }
        self.editor_keys(&pressed);
        if !ctrl {
            self.library_keys(&pressed);
        }
    }

    /// Ctrl with plus or minus zooms in and out, and Ctrl 0 goes back to the automatic scale.
    fn zoom_keys(&mut self, ctx: &egui::Context, pressed: &impl Fn(Key) -> bool) {
        if pressed(Key::Plus) || pressed(Key::Equals) {
            self.set_ui_scale(Some(crate::scale::step(ctx.zoom_factor(), true)));
        }
        if pressed(Key::Minus) {
            self.set_ui_scale(Some(crate::scale::step(ctx.zoom_factor(), false)));
        }
        if pressed(Key::Num0) {
            self.set_ui_scale(None);
        }
    }

    /// Shortcuts that work anywhere in the window, even while a dialog is open.
    fn app_keys(&mut self, ctrl: bool, shift: bool, pressed: &impl Fn(Key) -> bool) {
        if ctrl && pressed(Key::Z) && !shift {
            self.act(Action::Undo);
        }
        if ctrl && (pressed(Key::Y) || (shift && pressed(Key::Z))) {
            self.act(Action::Redo);
        }
        if ctrl && pressed(Key::S) {
            if shift {
                self.ask_save_as();
            } else {
                self.save_or_store();
            }
        }
        if ctrl && pressed(Key::O) {
            self.open_file_dialog(crate::file_dialog::Purpose::OpenFile);
        }
        if ctrl && pressed(Key::F) {
            self.lib.focus_search = true;
        }
        if ctrl && pressed(Key::Num1) {
            self.lib.tab = LibTab::Device;
        }
        if ctrl && pressed(Key::Num2) {
            self.lib.tab = LibTab::Factory;
        }
        if ctrl && pressed(Key::Num3) {
            self.lib.tab = LibTab::Files;
        }
        if ctrl && pressed(Key::Backtick) {
            self.console.open = !self.console.open;
        }
        if ctrl && pressed(Key::Comma) {
            self.settings_open = !self.settings_open;
        }
        if pressed(Key::F2) {
            self.ask_rename();
        }
        if pressed(Key::F1) {
            self.dialog = Some(Dialog::About);
        }
        if pressed(Key::Escape) && self.dialog.is_none() && !self.settings_open {
            self.lib.search.clear();
            self.board_drag = None;
        }
    }

    /// The arrow keys select a block, Space turns it on or off and T taps the tempo.
    fn editor_keys(&mut self, pressed: &impl Fn(Key) -> bool) {
        // This runs every frame, and a full `chain()` would copy the whole preset.
        let keys = self.doc.as_ref().map(Doc::chain_keys).unwrap_or_default();
        let n = keys.len();
        let doc_info = self.doc.as_ref().map(|d| (d.selected, keys.get(d.selected_index(n)).cloned()));
        if let Some((sel, key)) = doc_info {
            // A focused amp marker uses the arrow keys to move the amp.
            if !self.marker_focused {
                if pressed(Key::ArrowLeft) && sel > 0 {
                    self.act(Action::SelectBlock(sel - 1));
                }
                if pressed(Key::ArrowRight) && sel + 1 < n {
                    self.act(Action::SelectBlock(sel + 1));
                }
            }
            if pressed(Key::Space)
                && let Some(k) = key
            {
                self.act(Action::ToggleBlock(k, ToggleFrom::Keyboard));
            }
            if pressed(Key::T) {
                self.tap_tempo();
            }
        }
    }

    /// Up and down move the library cursor, and Enter opens its slot.
    fn library_keys(&mut self, pressed: &impl Fn(Key) -> bool) {
        let up = pressed(Key::ArrowUp);
        let down = pressed(Key::ArrowDown);
        if up || down {
            let cur = self.lib.cursor.or(self.doc_slot()).unwrap_or(0);
            let next = if up { cur.saturating_sub(1) } else { (cur + 1).min(SLOTS - 1) };
            self.lib.cursor = Some(next);
            self.lib.scroll_to = Some(next);
        }
        if pressed(Key::Enter)
            && let Some(c) = self.lib.cursor
        {
            self.act(Action::Open(Source::User(c)));
        }
    }

    /// Sets the selected block's TIME from the T key or the TAP button. The tempo comes from the
    /// last five taps at most, with no more than two seconds between them.
    pub fn tap_tempo(&mut self) {
        let now = self.now();
        let taps = &mut self.tap.taps;
        if taps.last().is_some_and(|t| now - t > 2.0) {
            taps.clear();
        }
        taps.push(now);
        if taps.len() > 5 {
            taps.remove(0);
        }
        if taps.len() >= 2 {
            let iv: Vec<f64> = taps.windows(2).map(|w| w[1] - w[0]).collect();
            let avg = iv.iter().sum::<f64>() / iv.len() as f64;
            // Taps at the same instant, or a clock that went back, give no tempo.
            if avg > 0.0 {
                self.tap.bpm = Some(60.0 / avg);
                self.apply_tap_time();
            }
        }
    }

    fn apply_tap_time(&mut self) {
        let Some(bpm) = self.tap.bpm else { return };
        let Some(d) = &self.doc else { return };
        let Some(slot) = d.selected_slot() else { return };
        let Some((_, model)) = self.model_of(&slot) else { return };
        let Some(time) = model.param("TIME") else { return };
        let div = slot_param(&slot, "TAP DIV").unwrap_or(3);
        let factor = usize::try_from(div)
            .ok()
            .and_then(|i| [2.0 / 3.0, 0.5, 0.75, 1.0, 2.0].get(i).copied())
            .unwrap_or(1.0);
        let secs = 60.0 / bpm * factor;
        // Find the raw value whose display is closest. This works for linear formats only.
        let Some(cat) = &self.catalog else { return };
        let target = format!("{secs:.3}");
        let raw = crate::fmt::parse(cat, time, &target)
            .or_else(|| crate::fmt::parse(cat, time, &format!("{}", (secs * 1000.0).round())))
            .unwrap_or(time.raw_min);
        let key = slot.key.clone();
        self.act(Action::SetParam { key, param: "TIME".into(), value: raw, begin: true });
    }
}
