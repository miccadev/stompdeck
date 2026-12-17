// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — dialogs and toasts
// Copyright (C) 2026 Micca Dev
//
// Draws everything that floats above the main window, from the floating picker and the toasts
// up to the settings sheet, the open dialog and the file dialog on top. The dialogs cover store,
// rename, backup and restore of the user bank, and connection problems.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! The settings sheet and the floating pickers are drawn in `panels/settings.rs` and
//! `panels/pickers.rs`. This module only decides when they show.

use eframe::egui::{
    self, Align, Align2, Area, Color32, Context, CursorIcon, Frame, Id, Layout, Margin, Modal, Order, Rect,
    ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2, pos2, vec2,
};

use stompdeck_core::model::DevicePreset;

use crate::app::{Action, Dialog, EditorApp, SLOTS, Toast, ToastKind};
use crate::theme::{self, p};
use crate::widgets::controls::{self, BtnKind, Tone};
use crate::widgets::icon;
use crate::widgets::tooltip::TipExt;

/// Dimmed backdrop behind modal dialogs.
pub(crate) const BACKDROP: Color32 = Color32::from_rgba_premultiplied(4, 5, 7, 209);
/// Longest preset name the unit stores, in characters.
const NAME_MAX: usize = 16;

/// A modal dialog frame `width` wide around `add`. Returns true when egui asks to close it, on Esc
/// or a click on the backdrop.
fn shell(ctx: &Context, id: &str, width: f32, add: impl FnOnce(&mut Ui)) -> bool {
    let t = p();
    let frame = Frame::new()
        .fill(t.bg1)
        .corner_radius(16)
        .inner_margin(Margin::same(22))
        .stroke(Stroke::new(1.0, t.line))
        .shadow(egui::Shadow { offset: [0, 30], blur: 60, spread: 0, color: Color32::from_black_alpha(153) });
    let resp = Modal::new(Id::unique(id)).backdrop_color(BACKDROP).frame(frame).show(ctx, |ui| {
        ui.set_width(width);
        ui.spacing_mut().item_spacing.y = 16.0;
        add(ui);
    });
    resp.should_close()
}

fn title(ui: &mut Ui, s: &str) {
    ui.label(theme::rt(s, theme::display(700, 18.0), p().hi));
}

fn body(ui: &mut Ui, s: &str) {
    ui.label(theme::rt(s, theme::ui(400, 13.0), p().mid));
}

/// A callout with an icon, tinted and outlined in the colour of `tone`.
fn callout(ui: &mut Ui, tone: Tone, icon_name: &str, text: &str) {
    let (base, fill, ring, _) = tone.colors();
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, ring))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                icon::paint(ui.painter(), icon_name, r, base, 1.6);
                ui.add(egui::Label::new(theme::rt(text, theme::ui(400, 12.5), p().hi)).wrap());
            });
        });
}

/// A right-aligned row of buttons. Returns the index of the one clicked.
fn buttons(ui: &mut Ui, items: &[(BtnKind, &str, bool)]) -> Option<usize> {
    let mut clicked = None;
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        for (i, (kind, label, enabled)) in items.iter().enumerate().rev() {
            if controls::button(ui, *kind, None, label, 36.0, *enabled).clicked() {
                clicked = Some(i);
            }
        }
    });
    clicked
}

/// A labelled path in a box with a Browse button beside it. Returns true when the button was
/// pressed.
fn path_row(ui: &mut Ui, label: &str, path: &str, enabled: bool) -> bool {
    let t = p();
    ui.label(theme::rt(label, theme::ui(600, 12.5), t.mid));
    let mut pressed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let bw = 92.0;
        let w = ui.available_width() - bw - 8.0;
        let (r, resp) = ui.allocate_exact_size(vec2(w, 38.0), Sense::hover());
        let pt = ui.painter();
        pt.rect_filled(r, 8.0, t.inset);
        pt.rect_stroke(r, 8.0, Stroke::new(1.0, t.line), StrokeKind::Inside);
        let (text, col) = if path.is_empty() { ("No file chosen", t.lo) } else { (path, t.hi) };
        let shown = theme::ellipsize(pt, text, theme::ui(400, 13.0), w - 20.0);
        theme::text(
            pt,
            pos2(r.left() + 10.0, r.center().y),
            Align2::LEFT_CENTER,
            shown,
            theme::ui(400, 13.0),
            col,
        );
        if !path.is_empty() {
            let _ = resp.tip(path);
        }
        pressed =
            controls::button(ui, BtnKind::Ghost, Some("folder"), "Browse\u{2026}", 38.0, enabled).clicked();
    });
    pressed
}

/// Labelled single-line text field, with a "n / max" character counter when `counter` is set.
fn field(ui: &mut Ui, label: &str, text: &mut String, counter: Option<usize>) -> egui::Response {
    let t = p();
    ui.horizontal(|ui| {
        ui.label(theme::rt(label, theme::ui(600, 12.5), t.mid));
        if let Some(max) = counter {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(theme::rt(
                    format!("{} / {max}", text.chars().count()),
                    theme::mono(400, 11.5),
                    t.tertiary,
                ));
            });
        }
    });
    ui.add(
        TextEdit::singleline(text)
            .font(theme::ui(400, 13.0))
            .desired_width(f32::INFINITY)
            .min_size(vec2(0.0, 38.0))
            .margin(Margin::symmetric(10, 10)),
    )
}

/// Steps of the "Backup all" dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BackupStep {
    /// Not started, so the destination can still be changed.
    Ready,
    /// Reading the user bank.
    Reading,
    /// The file is written.
    Done,
    /// Some slots could not be read. Nothing was written and a retry is offered.
    Failed,
    /// All read, but the file could not be written.
    WriteError,
}

/// A button of the "Backup all" dialog. What a press does depends on this, never on the label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BackupButton {
    Cancel,
    Start,
    ShowInFolder,
    RetryFailed,
    Close,
}

impl BackupButton {
    /// The button's label.
    pub(crate) fn label(self) -> &'static str {
        match self {
            BackupButton::Cancel => "Cancel",
            BackupButton::Start => "Start backup",
            BackupButton::ShowInFolder => "Show in folder",
            BackupButton::RetryFailed => "Retry failed",
            BackupButton::Close => "Close",
        }
    }
}

/// Buttons for each step, left to right, with the primary one last. `unit_ready` says a unit is
/// connected.
pub(crate) fn backup_buttons(step: BackupStep, unit_ready: bool) -> Vec<(BtnKind, BackupButton, bool)> {
    use BackupButton::*;
    match step {
        BackupStep::Ready => vec![(BtnKind::Ghost, Cancel, true), (BtnKind::Primary, Start, unit_ready)],
        BackupStep::Reading => vec![(BtnKind::Ghost, Cancel, true)],
        BackupStep::Done => vec![(BtnKind::Ghost, ShowInFolder, true), (BtnKind::Primary, Close, true)],
        BackupStep::Failed => {
            vec![(BtnKind::Ghost, RetryFailed, unit_ready), (BtnKind::Primary, Close, true)]
        }
        BackupStep::WriteError => vec![(BtnKind::Primary, Close, true)],
    }
}

/// Opens Explorer with the file selected.
fn show_in_folder(path: &str) {
    let _ = std::process::Command::new("explorer").arg(format!("/select,{path}")).spawn();
}

impl EditorApp {
    /// Step of the "Backup all" dialog. `started` is set once Start backup was pressed in it.
    pub(crate) fn backup_step(&self, started: bool) -> BackupStep {
        if !started {
            BackupStep::Ready
        } else if self.backup.is_some() {
            BackupStep::Reading
        } else if self.backup_failed.is_some() {
            BackupStep::Failed
        } else if self.backup_error.is_some() {
            BackupStep::WriteError
        } else if self.backup_done.is_some() {
            BackupStep::Done
        } else {
            // Cancelled or not begun yet, so back to the start.
            BackupStep::Ready
        }
    }
}

/// "1 preset", "3 presets" and so on.
pub fn presets_n(n: usize) -> String {
    crate::fmt::count(n, "preset")
}

/// The first character outside printable ASCII. The unit can only show and edit printable ASCII
/// in a preset name.
fn invalid_char(name: &str) -> Option<char> {
    name.chars().find(|c| !(' '..='~').contains(c))
}

/// A note under a name field naming the first character the unit cannot store.
fn charset_note(ui: &mut Ui, c: char) {
    ui.label(theme::rt(format!("Not supported on the device: {c}"), theme::ui(400, 12.0), p().danger_light));
}

/// A full-width progress bar filled to `fraction`.
fn progress_bar(ui: &mut Ui, fraction: f32) {
    let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
    ui.painter().rect_filled(bar, 3.0, p().bg3);
    ui.painter().rect_filled(
        Rect::from_min_size(bar.min, vec2(bar.width() * fraction, 6.0)),
        3.0,
        p().accent,
    );
}

impl EditorApp {
    /// Draws everything above the main window, back to front, from the picker and the toasts to
    /// Settings, the dialogs and the file dialog.
    pub fn overlays(&mut self, ctx: &Context) {
        // The floating picker is hidden while the unit is busy and comes back after.
        if !self.unit_busy {
            self.picker_window(ctx);
        }
        self.toasts_layer(ctx);
        if self.settings_open {
            self.settings_sheet(ctx);
        }
        self.dialog_layer(ctx);
        self.file_dialog_layer(ctx);
    }

    /// Draws the open dialog, if there is one.
    fn dialog_layer(&mut self, ctx: &Context) {
        let Some(dialog) = self.dialog.clone() else { return };
        let (close, next) = match dialog {
            Dialog::About => (self.about_window(ctx), None),
            Dialog::Update => (self.update_window(ctx), None),
            Dialog::Store { name, slot } => self.store_dialog(ctx, name, slot),
            Dialog::Rename { name } => self.rename_dialog(ctx, name),
            Dialog::Backup { path, started } => self.backup_dialog(ctx, path, started),
            Dialog::Restore { confirmed } => self.restore_dialog(ctx, confirmed),
            Dialog::ConnectionLost => (self.connection_lost_dialog(ctx), None),
            Dialog::DeviceNotReady(why) => (self.not_ready_dialog(ctx, &why), None),
        };
        if let Some(n) = next {
            self.dialog = Some(n);
        } else if close {
            self.dialog = None;
        }
    }

    /// The Store to device dialog, with the name, the user slot and an overwrite warning. Returns
    /// whether it closes and its next state.
    fn store_dialog(&mut self, ctx: &Context, mut name: String, slot: usize) -> (bool, Option<Dialog>) {
        let mut next: Option<Dialog> = None;
        let mut cancel = false;
        let mut slot = slot;
        let close = shell(ctx, "dlg_store", 520.0, |ui| {
            title(ui, "Store to device");
            field(ui, "Preset name", &mut name, Some(NAME_MAX));
            ui.horizontal(|ui| {
                ui.label(theme::rt("User slot", theme::ui(600, 12.0), p().mid));
                let mut one = slot + 1;
                ui.add(egui::DragValue::new(&mut one).range(1..=SLOTS).speed(0.2));
                slot = one.saturating_sub(1).min(SLOTS - 1);
            });
            let target = self.lib.user.get(slot).and_then(|s| s.name.clone());
            let same_slot = self.doc_slot() == Some(slot);
            if let Some(n) = &target {
                let msg = if same_slot {
                    format!("Slot {:02} \"{n}\" will be updated with your changes.", slot + 1)
                } else {
                    format!("Slot {:02} holds \"{n}\" — it will be overwritten.", slot + 1)
                };
                callout(ui, if same_slot { Tone::Signal } else { Tone::Danger }, "warning", &msg);
            }
            let bad = invalid_char(&name);
            if let Some(c) = bad {
                charset_note(ui, c);
            }
            let ok = self.is_ready()
                && !self.unit_busy
                && bad.is_none()
                && !name.trim().is_empty()
                && name.chars().count() <= NAME_MAX;
            let label = if target.is_some() && !same_slot {
                format!("Overwrite slot {:02}", slot + 1)
            } else {
                format!("Store to {:02}", slot + 1)
            };
            let kind = if target.is_some() && !same_slot { BtnKind::Danger } else { BtnKind::Primary };
            match buttons(ui, &[(BtnKind::Ghost, "Cancel", true), (kind, &label, ok)]) {
                Some(0) => cancel = true,
                Some(1) => {
                    self.store_to_slot(name.trim(), slot);
                    cancel = true;
                }
                _ => {}
            }
        }) || cancel;
        if !close {
            next = Some(Dialog::Store { name, slot });
        }
        (close, next)
    }

    /// The dialog that renames the open preset. Returns whether it closes and its next state.
    fn rename_dialog(&mut self, ctx: &Context, mut name: String) -> (bool, Option<Dialog>) {
        let mut next: Option<Dialog> = None;
        let mut done = false;
        let close = shell(ctx, "dlg_rename", 400.0, |ui| {
            title(ui, "Rename preset");
            field(ui, "Preset name", &mut name, Some(NAME_MAX)).request_focus();
            let bad = invalid_char(&name);
            if let Some(c) = bad {
                charset_note(ui, c);
            }
            let ok = bad.is_none() && name.chars().count() <= NAME_MAX;
            match buttons(ui, &[(BtnKind::Ghost, "Cancel", true), (BtnKind::Primary, "Rename", ok)]) {
                Some(0) => done = true,
                Some(1) => {
                    if let Some(d) = &mut self.doc {
                        d.begin("Rename");
                        d.set_name(&name);
                    }
                    done = true;
                }
                _ => {}
            }
        }) || done;
        if !close {
            next = Some(Dialog::Rename { name });
        }
        (close, next)
    }

    /// The Backup all dialog, with the destination, the progress and the result. Returns whether
    /// it closes and its next state.
    fn backup_dialog(&mut self, ctx: &Context, path: String, started: bool) -> (bool, Option<Dialog>) {
        let mut next: Option<Dialog> = None;
        let mut done = false;
        let mut browse = false;
        let step = self.backup_step(started);
        let ready = self.is_ready();
        let close = shell(ctx, "dlg_backup", 520.0, |ui| {
            title(ui, "Backup all user presets");
            body(ui, &format!("Reads all {SLOTS} user presets (read-only) and writes one .rp360b file."));
            browse = path_row(ui, "Destination", &path, step == BackupStep::Ready);
            if step != BackupStep::Ready {
                let n = self.user_read_count();
                progress_bar(ui, n as f32 / SLOTS as f32);
                ui.label(theme::rt(format!("Reading {n} / {SLOTS}"), theme::mono(400, 12.0), p().mid));
            }
            match step {
                BackupStep::Done => {
                    if let Some((pth, count)) = &self.backup_done {
                        callout(ui, Tone::On, "check", &format!("{count} presets saved to {pth}"));
                    }
                }
                BackupStep::Failed => {
                    let list = crate::app::slot_list(self.backup_failed.as_deref().unwrap_or_default());
                    callout(
                        ui,
                        Tone::Warn,
                        "warning",
                        &format!("Slots {list} could not be read. Nothing was written."),
                    );
                }
                BackupStep::WriteError => {
                    let e = self.backup_error.clone().unwrap_or_default();
                    callout(ui, Tone::Danger, "warning", &format!("The file could not be written: {e}"));
                }
                _ => {}
            }
            let items = backup_buttons(step, ready);
            let shown: Vec<_> = items.iter().map(|&(kind, b, enabled)| (kind, b.label(), enabled)).collect();
            match buttons(ui, &shown).map(|i| items[i].1) {
                Some(BackupButton::Cancel) => {
                    done = true;
                    if step == BackupStep::Reading {
                        self.backup = None;
                    }
                }
                Some(BackupButton::Close) => done = true,
                Some(BackupButton::Start | BackupButton::RetryFailed) => {
                    self.act(Action::StartBackup(path.clone()));
                    next = Some(Dialog::Backup { path: path.clone(), started: true });
                }
                Some(BackupButton::ShowInFolder) => {
                    if let Some((pth, _)) = &self.backup_done {
                        show_in_folder(pth);
                    }
                }
                None => {}
            }
        }) || done;
        if browse {
            self.open_file_dialog(crate::file_dialog::Purpose::Backup);
        }
        if !close && next.is_none() {
            next = Some(Dialog::Backup { path, started });
        }
        (close, next)
    }

    /// The Restore dialog, with the source, the slots that differ, a confirmation, the progress
    /// and the result. Returns whether it closes and its next state.
    fn restore_dialog(&mut self, ctx: &Context, mut confirmed: bool) -> (bool, Option<Dialog>) {
        let mut next: Option<Dialog> = None;
        let mut done = false;
        let mut browse = false;
        let close = shell(ctx, "dlg_restore", 520.0, |ui| {
            let t = p();
            let running = self.restore.is_some();
            title(ui, "Restore user presets");
            body(
                ui,
                "Writes presets from a .rp360b backup into the unit's user slots. Only slots that differ from the unit are written. The sound you are playing now does not change.",
            );
            let src = self.restore_src.as_ref().map(|(p, _)| p.clone()).unwrap_or_default();
            browse = path_row(ui, "Source file", &src, !running);
            let changes = self.restore_changes();
            let mut n_changed = 0;
            if let Some((_, presets)) = &self.restore_src {
                let summary = match &changes {
                    None => format!("Reading the unit's presets… {} / {SLOTS}", self.user_read_count()),
                    Some(c) => {
                        n_changed = c.iter().filter(|x| **x).count();
                        format!("{n_changed} of {} slots differ from the unit", presets.len())
                    }
                };
                ui.label(theme::rt(summary, theme::ui(600, 12.5), t.mid));
                // Two-column preview, with a dot on each slot that differs from the unit.
                self.restore_preview(ui, presets, &changes);
                if !running && self.restore_done.is_none() {
                    callout(
                        ui,
                        Tone::Danger,
                        "warning",
                        "Changed slots are overwritten for good. Make a backup of the unit first with Backup all\u{2026} in the toolbar.",
                    );
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut confirmed, "");
                        ui.label(theme::rt(
                            "I have a backup of the current device bank",
                            theme::ui(600, 12.5),
                            t.hi,
                        ));
                    });
                }
            }
            if let Some(job) = &self.restore {
                progress_bar(ui, job.done as f32 / job.total.max(1) as f32);
                ui.label(theme::rt(
                    format!("Writing {} / {}", job.done, job.total),
                    theme::mono(400, 12.0),
                    t.mid,
                ));
            }
            if let Some((written, failed)) = &self.restore_done {
                if failed.is_empty() {
                    callout(ui, Tone::On, "check", &format!("{} written to the unit.", presets_n(*written)));
                } else {
                    let list: Vec<String> = failed.iter().map(|n| format!("{:02}", n + 1)).collect();
                    callout(
                        ui,
                        Tone::Warn,
                        "warning",
                        &format!("{} written. Not written: slots {}.", presets_n(*written), list.join(", ")),
                    );
                }
            }
            let can = confirmed
                && n_changed > 0
                && !running
                && self.is_ready()
                && !self.unit_busy
                && self.restore_done.is_none();
            let label = format!("Restore {}", presets_n(n_changed));
            match buttons(
                ui,
                &[
                    (BtnKind::Ghost, if running { "Stop" } else { "Close" }, true),
                    (BtnKind::Danger, &label, can),
                ],
            ) {
                Some(0) if running => self.cancel_restore(),
                Some(0) => done = true,
                Some(1) => {
                    confirmed = false;
                    self.act(Action::StartRestore);
                }
                _ => {}
            }
        }) || done;
        if browse {
            self.open_file_dialog(crate::file_dialog::Purpose::Restore);
        }
        // Closing does not stop a running restore. It carries on and a toast reports the end.
        if !close && next.is_none() {
            next = Some(Dialog::Restore { confirmed });
        }
        (close, next)
    }

    /// Restore preview in two columns, with the slot number, a dot when the slot differs and the
    /// backup's name. The tooltip shows the name on the unit.
    fn restore_preview(&self, ui: &mut Ui, presets: &[DevicePreset], changes: &Option<Vec<bool>>) {
        let t = p();
        Frame::new().fill(t.bg0).corner_radius(10).inner_margin(Margin::same(6)).show(ui, |ui| {
            ScrollArea::vertical().max_height(240.0).auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 2.0);
                let half = presets.len().div_ceil(2);
                ui.columns(2, |cols| {
                    for (n, pr) in presets.iter().enumerate() {
                        let col = &mut cols[usize::from(n >= half)];
                        let changed = changes.as_ref().is_some_and(|c| c[n]);
                        let unit = self.lib.user[n].name.clone().unwrap_or_default();
                        let name = pr.name().unwrap_or("").to_owned();
                        let r = col.horizontal(|ui| {
                            ui.label(theme::rt(format!("{:02}", n + 1), theme::mono(400, 11.5), t.tertiary));
                            let (dot, c) = if changed { ("●", t.warn) } else { ("·", t.tertiary) };
                            ui.label(theme::rt(dot, theme::ui(700, 11.5), c));
                            ui.add(
                                egui::Label::new(theme::rt(
                                    &name,
                                    theme::ui(400, 12.0),
                                    if changed { t.hi } else { t.mid },
                                ))
                                .truncate(),
                            );
                        });
                        if changed {
                            r.response.tip(format!("Unit now: {unit}"));
                        }
                    }
                });
            });
        });
    }

    /// Offers to work offline or reconnect after the unit stopped answering. Returns whether it
    /// closes.
    fn connection_lost_dialog(&mut self, ctx: &Context) -> bool {
        let mut choice = None;
        let close = shell(ctx, "dlg_lost", 400.0, |ui| {
            title(ui, "Connection lost");
            body(ui, "The unit stopped answering.");
            choice =
                buttons(ui, &[(BtnKind::Ghost, "Work offline", true), (BtnKind::Primary, "Reconnect", true)]);
        }) || choice.is_some();
        match choice {
            Some(0) => self.act(Action::WorkOffline),
            Some(1) => self.act(Action::Connect),
            _ => {}
        }
        close
    }

    /// The handshake failed. Returns whether it closes.
    fn not_ready_dialog(&self, ctx: &Context, why: &str) -> bool {
        let mut pressed = false;
        shell(ctx, "dlg_notready", 400.0, |ui| {
            title(ui, "Device not ready");
            callout(
                ui,
                Tone::Danger,
                "error",
                &format!(
                    "The unit did not finish connecting ({why}). It may be busy or running firmware this app does not support. This app never updates firmware."
                ),
            );
            pressed = buttons(ui, &[(BtnKind::Primary, "Close", true)]).is_some();
        }) || pressed
            || dismiss_keys(ctx)
    }

    // -----------------------------------------------------------------------
    // Toasts
    // -----------------------------------------------------------------------

    /// Toasts stacked bottom-right above the console, newest lowest. Errors stay until closed, and
    /// the others go after 5 s unless the pointer is over them.
    fn toasts_layer(&mut self, ctx: &Context) {
        let t = p();
        let now = self.now();
        let screen = ctx.content_rect();
        let bottom = screen.bottom() - self.console_h() - 16.0;
        let mut y = bottom;
        let mut remove: Vec<u64> = Vec::new();
        let mut run: Vec<Action> = Vec::new();
        let toasts: Vec<Toast> = self.toasts.clone();
        for toast in toasts.iter().rev() {
            let sticky = toast.kind == ToastKind::Error;
            let id = Id::unique(("toast", toast.id));
            let hovered = ctx.data(|d| d.get_temp::<bool>(id.with("h"))).unwrap_or(false);
            if !sticky && !hovered && now - toast.created > 5.0 {
                remove.push(toast.id);
                continue;
            }
            let slide = ((now - toast.created) / 0.18).clamp(0.0, 1.0) as f32;
            let h = 14.0 * 2.0
                + 18.0
                + if toast.body.is_empty() { 0.0 } else { 18.0 }
                + if toast.action.is_some() { 22.0 } else { 0.0 };
            let rect = Rect::from_min_size(
                pos2(screen.right() - 16.0 - 320.0 + (1.0 - slide) * 40.0, y - h),
                vec2(320.0, h),
            );
            y = rect.top() - 8.0;
            Area::new(id).order(Order::Foreground).fixed_pos(rect.min).show(ctx, |ui| {
                let (r, resp) = ui.allocate_exact_size(rect.size(), Sense::click());
                ui.multiply_opacity(slide);
                let pt = ui.painter();
                crate::paint::shadow(pt, r, 12.0, 12.0, 24.0, 0.0, Color32::from_black_alpha(102));
                pt.rect_filled(r, 12.0, t.bg2);
                pt.rect_stroke(r, 12.0, Stroke::new(1.0, t.line), StrokeKind::Inside);
                let col = match toast.kind {
                    ToastKind::Success => t.on,
                    ToastKind::Error => t.danger,
                    ToastKind::Warn => t.warn,
                    ToastKind::Info => t.signal,
                };
                controls::dot(pt, pos2(r.left() + 14.0 + 4.5, r.top() + 14.0 + 8.0), 9.0, col, true);
                let tx = r.left() + 34.0;
                theme::text(
                    pt,
                    pos2(tx, r.top() + 14.0),
                    Align2::LEFT_TOP,
                    &toast.title,
                    theme::ui(600, 13.0),
                    t.hi,
                );
                let mut by = r.top() + 14.0 + 20.0;
                if !toast.body.is_empty() {
                    let b = theme::ellipsize(pt, &toast.body, theme::ui(400, 12.0), r.right() - 14.0 - tx);
                    theme::text(pt, pos2(tx, by), Align2::LEFT_TOP, b, theme::ui(400, 12.0), t.mid);
                    by += 20.0;
                }
                if let Some((label, action)) = &toast.action {
                    let ar = theme::text(
                        pt,
                        pos2(tx, by),
                        Align2::LEFT_TOP,
                        label,
                        theme::ui(600, 12.0),
                        t.accent_light,
                    );
                    let aresp = ui.interact(ar.expand(3.0), id.with("a"), Sense::click());
                    if aresp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        run.push(action.clone());
                        remove.push(toast.id);
                    }
                }
                let cr = Rect::from_center_size(pos2(r.right() - 16.0, r.top() + 16.0), Vec2::splat(16.0));
                icon::paint(pt, "close", cr, if resp.hovered() { t.mid } else { t.lo }, 1.4);
                if ui.interact(cr.expand(4.0), id.with("x"), Sense::click()).clicked() {
                    remove.push(toast.id);
                }
                ctx.data_mut(|d| d.insert_temp(id.with("h"), resp.hovered()));
            });
            if !sticky || slide < 1.0 {
                ctx.request_repaint_after(std::time::Duration::from_millis(if slide < 1.0 {
                    16
                } else {
                    250
                }));
            }
        }
        if !remove.is_empty() {
            self.toasts.retain(|t| !remove.contains(&t.id));
        }
        for a in run {
            self.act(a);
        }
    }
}

/// True on Enter or Escape, which dismiss a dialog whose only action is to close, such as About.
/// `Modal::should_close` reports Escape too, but this check does not depend on it.
pub(crate) fn dismiss_keys(ctx: &Context) -> bool {
    ctx.input(|i| i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Escape))
}
