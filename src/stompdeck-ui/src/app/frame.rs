// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — the frame loop
// Copyright (C) 2026 Micca Dev
//
// Runs one frame of the window. Background events come first, then the panels and overlays,
// then the queued actions and the work on the link.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::path::Path;

use eframe::egui::{self, Frame, Margin};

use super::connection::GRACEFUL_CLOSE;
use super::{BACKGROUND_PAUSE, EditorApp, TITLEBAR_H, TOOLBAR_H};
use crate::doc::Source;
use crate::theme::p;

/// The pointer moved, pressed or scrolled, or a key was used in this frame.
///
/// A slot read takes about 0.65 s and cannot be split, as the unit nacks `rc` below
/// `banks/<bank>/<n>`. Background reads therefore stop while the user moves towards a control, so
/// the first edit finds the link free.
fn user_is_active(i: &egui::InputState) -> bool {
    i.pointer.any_pressed()
        || i.pointer.delta() != egui::Vec2::ZERO
        || i.events.iter().any(|e| {
            matches!(e, egui::Event::MouseWheel { .. } | egui::Event::Key { .. } | egui::Event::Text(_))
        })
}

/// The window title, with the open preset or file after the app name. A `.rp360p` shows its file
/// name and anything else the preset name. A bank preset without a name falls back to the bank's
/// file name.
pub(super) fn window_title(source: Option<&Source>, name: Option<&str>) -> String {
    let file = |p: &str| Path::new(p).file_name().map(|f| f.to_string_lossy().into_owned());
    let name = name.map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned);
    let shown = match source {
        None => None,
        Some(Source::File(p, None)) => file(p).or(name),
        Some(Source::File(p, Some(_))) => name.or_else(|| file(p)),
        Some(_) => name,
    };
    match shown {
        Some(n) => format!("{} — {n}", crate::APP_NAME),
        None => crate::APP_NAME.to_owned(),
    }
}

impl EditorApp {
    /// Lays out the title bar, toolbar, console, library and main area.
    fn panels(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let t = p();

        egui::Panel::top("titlebar")
            .exact_size(TITLEBAR_H)
            .frame(Frame::new().fill(t.bg0).inner_margin(Margin::symmetric(16, 0)))
            .show(ui, |ui| self.titlebar(ui));
        egui::Panel::top("toolbar")
            .exact_size(TOOLBAR_H)
            .frame(Frame::new().fill(t.toolbar).inner_margin(Margin::symmetric(12, 0)))
            .show(ui, |ui| self.toolbar(ui));
        let console = egui::Panel::bottom("console").frame(Frame::new().fill(t.console));
        let console = if self.console.open {
            console
                .resizable(true)
                .default_size(self.console.height)
                .size_range(120.0..=(ctx.content_rect().height() * 0.5).max(130.0))
        } else {
            console.resizable(false).exact_size(crate::panels::console::COLLAPSED_H)
        };
        console.show(ui, |ui| self.console_panel(ui));
        egui::Panel::left("library")
            .resizable(true)
            .default_size(280.0)
            .size_range(220.0..=420.0)
            .frame(Frame::new().fill(t.bg1).inner_margin(Margin::same(12)))
            .show(ui, |ui| self.library(ui));
        egui::CentralPanel::default().frame(Frame::new().fill(t.bg0)).show(ui, |ui| self.main_area(ui));
    }

    /// Runs the frame's actions after drawing, then the link work and saving that follow them.
    fn after_frame(&mut self, ctx: &egui::Context) {
        let actions = std::mem::take(&mut self.actions);
        for a in actions {
            self.apply(a);
        }
        let input = ctx.input(user_is_active);
        if input && let Some(c) = &mut self.client {
            c.pause_background(std::time::Instant::now() + BACKGROUND_PAUSE);
        }
        self.flush_reread();
        let focused = ctx.input(|i| i.focused);
        if focused && !self.lib.had_focus {
            self.lib.files_scanned = false;
        }
        self.lib.had_focus = focused;
        self.safety_tick(focused, input);
        self.sync_device();
        self.flush_globals();
        self.maybe_start_bank_check();
        self.pedal_watch_tick(input || ctx.input(|i| i.pointer.any_down()));
        self.poll_cache_writes();
        self.save_user_cache(false);
        self.save_settings_if_changed();
        // No repaint is asked for here. The client thread wakes the UI when it has events.
        self.console.flush_file();
    }
}

impl eframe::App for EditorApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        crate::widgets::tooltip::set_reduce_motion(&ctx, self.reduce_motion);
        self.end_gesture_if_released(ctx.input(|i| i.pointer.any_down()));
        self.poll_background();
        while let Some(r) = self.handover.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.forwarded(&ctx, r);
        }
        self.auto_connect_tick();
        self.update_tick(&ctx);
        let title =
            window_title(self.doc.as_ref().map(|d| &d.source), self.doc.as_ref().and_then(|d| d.buf.name()));
        if title != self.window_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }
        if let Some(port) = self.auto_connect.take() {
            self.connect(port);
        }
        // The splash sits above everything, so it takes Esc and Enter before shortcuts and
        // dialogs.
        self.splash_keys(&ctx);
        self.shortcuts(&ctx);
        match self.preview().ppp {
            // Screenshots use a fixed physical scale, so divide the target by the system scale.
            Some(target) => {
                let z = target * ctx.zoom_factor() / ctx.pixels_per_point();
                if (ctx.zoom_factor() - z).abs() > 1e-4 {
                    ctx.set_zoom_factor(z);
                }
            }
            None => crate::scale::apply(&ctx, self.ui_scale),
        }
        self.panels(ui, &ctx);
        self.overlays(&ctx);
        self.splash_overlay(&ctx);
        self.after_frame(&ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Close in place, as a background thread would die with the process.
        if let Some(c) = self.client.take() {
            c.shutdown_graceful(GRACEFUL_CLOSE);
        }
        self.save_user_cache(true);
        self.console.flush_file();
    }
}
