// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — title bar and toolbar
// Copyright (C) 2026 Micca Dev
//
// Draws the two bars at the top of the main window. The title bar shows the connection status,
// Connect and Disconnect, the open preset and the master level. The toolbar holds the edit,
// file, device and window commands.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use eframe::egui::{self, Align, Align2, Id, Layout, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};
use stompdeck_core::client::Handshake;
use stompdeck_core::protocol::json::{firmware_display, model_label};

use crate::app::{Action, Dialog, EditorApp};
use crate::doc::Source;
use crate::globals::GlobalId;
use crate::theme::{self, alpha, p};
use crate::widgets::controls::{self, BtnKind, IconBtn, Tone, icon_button, vdivider};
use crate::widgets::global_slider::{Look, Mode, Out, global_slider, mode_for, value_text};
use crate::widgets::tooltip::{Tip, TipExt};
use stompdeck_look::brand::paint_app_mark;

impl EditorApp {
    /// The connected unit's model name, taken from the device `ID`. An unknown ID is shown as it
    /// is, and `None` means the ID has not been read yet.
    pub fn unit_model(&self) -> Option<String> {
        let id = self.unit_id.as_deref()?;
        Some(model_label(id).map_or_else(|| id.to_owned(), str::to_owned))
    }

    /// The unit's model and firmware version, for the About window and the status pill's tooltip.
    pub fn unit_line(&self) -> Option<String> {
        if !self.is_ready() {
            return None;
        }
        let model = self.unit_model().unwrap_or_else(|| "unknown model".into());
        Some(match self.firmware {
            Some(v) => format!("{model} · firmware {}", firmware_display(v)),
            None => model,
        })
    }

    /// Tone, text and pulse flag of the status pill in the title bar.
    pub fn status(&self) -> (Tone, String, bool) {
        // A busy unit, with `system/MODE` at 1, is left out of the status on purpose.
        match self.handshake() {
            None | Some(Handshake::Disconnected) => {
                if self.conn_lost {
                    (Tone::Danger, "Connection lost".into(), false)
                } else if self.offline {
                    (Tone::Warn, "Offline".into(), false)
                } else if self.not_ready.is_some() {
                    (Tone::Danger, "Device not ready".into(), false)
                } else {
                    (Tone::Neutral, "Not connected".into(), false)
                }
            }
            // The UI never names the port, not even while it opens the port and runs the handshake.
            Some(
                Handshake::Opening
                | Handshake::ReadingState
                | Handshake::ReadingVersion
                | Handshake::Subscribing,
            ) => (Tone::Signal, "Connecting…".into(), true),
            Some(Handshake::Failed(_)) => (Tone::Danger, "Device not ready".into(), false),
            Some(Handshake::Ready) => {
                if self.reading() {
                    (Tone::Signal, format!("Reading {} / {}", self.user_progress(), crate::app::SLOTS), false)
                } else {
                    // Only the model. The firmware is in the tooltip and the About window.
                    let text = self
                        .unit_model()
                        .map_or_else(|| "Connected".to_owned(), |m| format!("Connected · {m}"));
                    (Tone::On, text, false)
                }
            }
        }
    }

    /// Draws the title bar with the app mark, the connection status and activity, Connect, the
    /// preset badge, the master level and the update pill.
    pub fn titlebar(&mut self, ui: &mut Ui) {
        let t = p();
        let now = self.now();
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            // The app mark opens About.
            let (r, resp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
            paint_app_mark(ui.painter(), r);
            if resp.tip(format!("About {}", crate::APP_NAME)).clicked() {
                self.dialog = Some(Dialog::About);
            }
            // The product name in two weights.
            let (f_name, f_editor) = (theme::display(700, 16.0), theme::display(500, 16.0));
            let width = theme::text_width(ui.painter(), "Stompdeck", f_name.clone(), 0.0)
                + 4.0
                + theme::text_width(ui.painter(), "Editor", f_editor.clone(), 0.0);
            let (r, _) = ui.allocate_exact_size(vec2(width.ceil(), 28.0), Sense::hover());
            let w = theme::text(
                ui.painter(),
                pos2(r.left(), r.center().y),
                Align2::LEFT_CENTER,
                "Stompdeck",
                f_name,
                t.hi,
            );
            theme::text(
                ui.painter(),
                pos2(w.right() + 4.0, r.center().y),
                Align2::LEFT_CENTER,
                "Editor",
                f_editor,
                t.mid,
            );
            vdivider(ui, 24.0, t.line_soft, 0.0);

            let connected = self.client.is_some();

            // The update pill shows only when a newer release is known and not skipped.
            self.update_pill(ui);

            // The status pill pulses while connecting.
            let (tone, text, pulse) = self.status();
            let a = if pulse {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
                0.45 + 0.55 * (0.5 + 0.5 * (now * std::f64::consts::TAU).cos() as f32)
            } else {
                1.0
            };
            let resp = controls::pill(ui, tone, &text, 28.0, true, a, None);
            let resp = match self.unit_line() {
                Some(unit) => resp.tip(Tip::new(format!("Connected unit: {unit}"))),
                _ => resp,
            };
            if resp.clicked() {
                if self.conn_lost {
                    self.act(Action::Connect);
                } else if let Some(why) = self.not_ready.clone() {
                    self.dialog = Some(Dialog::DeviceNotReady(why));
                }
            }

            // TX and RX activity lights.
            if connected {
                let (r, _) = ui.allocate_exact_size(vec2(62.0, 20.0), Sense::hover());
                for (i, (lbl, col, last)) in
                    [("TX", t.accent, self.last_tx), ("RX", t.signal, self.last_rx)].into_iter().enumerate()
                {
                    let x = r.left() + i as f32 * 32.0;
                    let lit = now - last < 0.08;
                    let c = pos2(x + 3.0, r.center().y);
                    controls::dot(ui.painter(), c, 6.0, if lit { col } else { alpha(col, 0.25) }, lit);
                    theme::text(
                        ui.painter(),
                        pos2(x + 9.0, r.center().y),
                        Align2::LEFT_CENTER,
                        lbl,
                        theme::mono(500, 10.0),
                        t.tertiary,
                    );
                    if lit {
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(85));
                    }
                }
            }

            // Connect, Cancel while connecting, or Disconnect.
            let connecting =
                connected && !self.is_ready() && !matches!(self.handshake(), Some(Handshake::Failed(_)));
            if !connected {
                // Connects to the unit it finds, and keeps looking if there is none yet.
                if controls::button(ui, BtnKind::Primary, Some("connect"), "Connect", 30.0, true).clicked() {
                    self.act(Action::Connect);
                }
            } else if connecting {
                let r = controls::spinner_button(ui, BtnKind::Ghost, "Cancel", 30.0, now, t.signal);
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
                if r.clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    self.act(Action::Disconnect);
                }
            } else if controls::button(ui, BtnKind::Ghost, Some("disconnect"), "Disconnect", 30.0, true)
                .clicked()
            {
                self.act(Action::Disconnect);
            }

            // The preset badge and the master level sit on the right.
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                self.preset_badge(ui);
                self.master_control(ui);
            });
        });
    }

    fn preset_badge(&mut self, ui: &mut Ui) {
        let t = p();
        let Some(d) = &self.doc else { return };
        let slot = d.source.slot_label();
        let name = d.buf.name().unwrap_or("(unnamed)").to_owned();
        let dirty = d.dirty();
        let font = theme::ui(600, 13.0);
        let nw = theme::text_width(ui.painter(), &name, font.clone(), 0.0);
        let w = 12.0 + 22.0 + 8.0 + nw + if dirty { 16.0 } else { 0.0 } + 12.0;
        let (r, resp) = ui.allocate_exact_size(vec2(w, 32.0), Sense::click());
        let pt = ui.painter();
        pt.rect_filled(r, 8.0, if resp.hovered() { t.bg3 } else { t.bg2 });
        pt.rect_stroke(r, 8.0, Stroke::new(1.0, t.line), egui::StrokeKind::Inside);
        theme::text(
            pt,
            pos2(r.left() + 12.0, r.center().y),
            Align2::LEFT_CENTER,
            &slot,
            theme::mono(600, 13.0),
            t.accent_light,
        );
        theme::text(pt, pos2(r.left() + 42.0, r.center().y), Align2::LEFT_CENTER, &name, font, t.hi);
        if dirty {
            controls::dot(pt, pos2(r.right() - 16.0, r.center().y), 8.0, t.warn, true);
        }
        let src = d.source.clone();
        let resp = if dirty && matches!(src, Source::File(..)) {
            resp.tip("Edited · not saved — Save keeps it in the file")
        } else if dirty {
            resp.tip("Edited · not stored — Store keeps it on the unit")
        } else {
            resp.tip("Show in library")
        };
        if resp.clicked()
            && let Source::User(n) = src
        {
            self.lib.tab = crate::app::LibTab::Device;
            self.lib.flash = Some((n, self.now()));
            self.lib.scroll_to = Some(n);
        }
    }

    /// The master level slider for the device global `system/MASTERVOL`, which is not preset data.
    /// It is dimmed while offline or while the unit is busy.
    fn master_control(&mut self, ui: &mut Ui) {
        let t = p();
        let id = GlobalId::Master;
        let raw = self.globals.get(id).shown();
        let mode = self.global_mode(raw);
        let value = value_text(id, raw);
        let label_w = theme::text_width(ui.painter(), "MASTER", theme::ui(700, 10.0), 0.12);
        let value_w = 18.0;
        let w = label_w + 8.0 + 64.0 + 12.0 + 6.0 + value_w;
        let (r, _) = ui.allocate_exact_size(vec2(w.ceil(), 28.0), Sense::hover());
        let mut pt = ui.painter().clone();
        if mode == Mode::Off {
            pt.multiply_opacity(0.4);
        }
        let lr = controls::caps(&pt, pos2(r.left(), r.center().y), Align2::LEFT_CENTER, "MASTER", t.tertiary);
        // Leave half a thumb of room at each end of the track.
        let track =
            Rect::from_center_size(pos2(lr.right() + 8.0 + 6.0 + 32.0, r.center().y), vec2(64.0, 4.0));
        let look = Look {
            track_h: 4.0,
            thumb_d: 12.0,
            track: t.bg3,
            fill: t.accent,
            origin: 0,
            tick: false,
            ring: false,
        };
        let (resp, out) =
            global_slider(ui, Id::unique("master_level"), track, 24.0, id, raw, mode, &look, None);
        theme::text(
            &pt,
            pos2(track.right() + 6.0 + 6.0, r.center().y),
            Align2::LEFT_CENTER,
            &value,
            theme::mono(500, 12.0),
            t.hi,
        );
        let _ = resp.tip(Tip::new(format!("Master level \u{b7} {value} \u{b7} all presets")));
        self.apply_global(id, out);
    }

    /// Interaction mode of a device-global control, such as the master level.
    pub fn global_mode(&self, raw: Option<i64>) -> Mode {
        mode_for(self.is_ready(), self.unit_busy, raw.is_some())
    }

    /// Acts on what a device-global slider reported this frame. A new value is sent, and a release
    /// without a new value ends the drag.
    pub(crate) fn apply_global(&mut self, id: GlobalId, out: Out) {
        match out.value {
            Some(v) => self.set_global(id, v, out.released),
            None if out.released => self.release_global(id),
            None => {}
        }
    }

    /// The toolbar with the edit, file and device commands, and a pill showing whether the open
    /// preset is live on the unit.
    pub fn toolbar(&mut self, ui: &mut Ui) {
        let t = p();
        let has_doc = self.doc.is_some();
        let can_undo = self.doc.as_ref().is_some_and(|d| d.can_undo());
        let can_redo = self.doc.as_ref().is_some_and(|d| d.can_redo());
        let undo_tip = self
            .doc
            .as_ref()
            .and_then(|d| d.undo_label())
            .map_or("Undo".to_owned(), |l| format!("Undo: {l}"));
        let redo_tip = self
            .doc
            .as_ref()
            .and_then(|d| d.redo_label())
            .map_or("Redo".to_owned(), |l| format!("Redo: {l}"));
        let en = |e: bool| IconBtn { enabled: e, ..Default::default() };
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if icon_button(ui, "undo", &undo_tip, "Ctrl+Z", en(can_undo)).clicked() {
                self.act(Action::Undo);
            }
            if icon_button(ui, "redo", &redo_tip, "Ctrl+Y", en(can_redo)).clicked() {
                self.act(Action::Redo);
            }
            vdivider(ui, 20.0, t.line, 8.0);
            if icon_button(ui, "copy", "Copy preset", "Ctrl+C", en(has_doc)).clicked() {
                self.act(Action::CopyPreset);
            }
            if icon_button(
                ui,
                "paste",
                "Paste preset into the editor",
                "Ctrl+V",
                en(has_doc && self.clipboard.is_some()),
            )
            .clicked()
            {
                self.act(Action::PastePreset);
            }
            vdivider(ui, 20.0, t.line, 8.0);
            if icon_button(ui, "open-file", "Open file…", "Ctrl+O", IconBtn::on()).clicked() {
                self.open_file_dialog(crate::file_dialog::Purpose::OpenFile);
            }
            if icon_button(ui, "save", "Save to file", "Ctrl+S", en(has_doc)).clicked() {
                self.save_file();
            }
            if icon_button(ui, "save-as", "Save as…", "Ctrl+Shift+S", en(has_doc)).clicked() {
                self.ask_save_as();
            }
            vdivider(ui, 20.0, t.line, 8.0);
            let store_tip = match self.doc_slot() {
                Some(n) => format!("Store to {:02}", n + 1),
                None => "Store to device".into(),
            };
            if icon_button(
                ui,
                "store-to-device",
                &store_tip,
                "Ctrl+S",
                en(has_doc),
            )
            .clicked()
            {
                self.ask_store();
            }
            if icon_button(ui, "rename", "Rename", "F2", en(has_doc)).clicked() {
                self.ask_rename();
            }
            vdivider(ui, 20.0, t.line, 8.0);
            if icon_button(ui, "backup", "Backup all…", "", en(self.is_ready())).clicked() {
                self.dialog = Some(Dialog::Backup { path: self.default_backup_path(), started: false });
            }
            // Restore writes the changed slots one at a time, each with its own `ssc banks/user`.
            if icon_button(
                ui,
                "restore",
                "Restore all…",
                "",
                en(self.is_ready()),
            )
            .clicked()
            {
                self.ask_restore();
            }
            vdivider(ui, 20.0, t.line, 8.0);
            if icon_button(ui, "search", "Search", "Ctrl+F", IconBtn::on()).clicked() {
                self.lib.focus_search = true;
            }
            vdivider(ui, 20.0, t.line, 8.0);
            if icon_button(
                ui,
                "settings",
                "Settings",
                "Ctrl+,",
                IconBtn { enabled: true, toggled: self.settings_open },
            )
            .clicked()
            {
                self.settings_open = !self.settings_open;
            }
            if icon_button(ui, "help", "Help", "F1", IconBtn::on()).clicked() {
                self.dialog = Some(Dialog::About);
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                // While connected, show whether the open preset is the one on the unit.
                if self.is_ready() && self.doc.is_some() {
                    let live = self.synced.is_some();
                    let (tone, text, tip) = if live {
                        (
                            Tone::On,
                            "Live on unit",
                            "Edits go to the unit straight away. Store keeps them in a user slot.",
                        )
                    } else {
                        (
                            Tone::Neutral,
                            "Editor only",
                            "This preset is a file and is not on the unit. Load to device or Store sends it there.",
                        )
                    };
                    let _ = controls::pill(ui, tone, text, 26.0, live, 1.0, None).tip(tip);
                }
            });
        });
    }
}
