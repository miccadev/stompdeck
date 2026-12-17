// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — preset library panel
// Copyright (C) 2026 Micca Dev
//
// The preset library on the left of the main window. It lists the unit's user and factory banks
// and the preset files in a folder, with search and filters. Clicking a row opens the preset in
// the editor.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Bank rows take their block summaries from the per-slot [`SlotSummary`] cache.

use eframe::egui::{
    self, Align2, Color32, CursorIcon, Id, Rect, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2,
    pos2, vec2,
};
use std::path::Path;

use stompdeck_core::model::DevicePreset;

use super::library_summary::SlotSummary;
use crate::app::{Action, EditorApp, LibTab, SLOTS};
use crate::doc::Source;
use crate::theme::{self, alpha, p};
use crate::widgets::controls::{self, chip};
use crate::widgets::icon;
use crate::widgets::tooltip::TipExt;

pub use super::library_summary::SummaryCache;

/// One row to draw. A bank row only points at its slot, and the preset and its
/// [`SlotSummary`] are looked up in `self.lib` when the row is drawn.
struct Row {
    source: Source,
    slot_text: String,
    name: Option<String>,
    preset: RowPreset,
    error: Option<String>,
    loading: bool,
    /// Set on the header row of a bank file, with its path and whether it is expanded.
    bank_header: Option<(std::path::PathBuf, bool)>,
}

/// Where a row's preset lives. Both kinds are looked up through the row's `source` when it is
/// drawn, so a header click that collapses a bank file part-way through the list only leaves the
/// later rows of that bank without a preset for one frame.
enum RowPreset {
    None,
    /// The bank slot named by the row's `source`.
    Slot,
    /// The preset file, or the preset of an expanded bank file, named by the row's `source`.
    File,
}

impl RowPreset {
    fn is_some(&self) -> bool {
        !matches!(self, RowPreset::None)
    }
}

/// Height of one list row. Rows are 2 points apart.
const ROW_H: f32 = 38.0;

impl EditorApp {
    /// Draws the library column.
    pub fn library(&mut self, ui: &mut Ui) {
        let w = ui.available_width();
        // Source tabs.
        let sel = match self.lib.tab {
            LibTab::Device => 0,
            LibTab::Factory => 1,
            LibTab::Files => 2,
        };
        if let Some(i) =
            controls::tabs(ui, Id::unique("libtabs"), &["Device", "Factory", "Files"], sel, vec2(w, 34.0))
        {
            self.lib.tab = [LibTab::Device, LibTab::Factory, LibTab::Files][i];
        }
        if self.lib.tab == LibTab::Factory {
            self.read_factory_bank();
        }
        if self.lib.tab == LibTab::Files {
            self.refresh_bank_file_summaries();
        } else {
            // The user bank feeds the amp filter on both bank tabs.
            self.refresh_summaries(false);
            if self.lib.tab == LibTab::Factory {
                self.refresh_summaries(true);
            }
        }
        ui.add_space(2.0);

        self.search_field(ui, w);
        ui.add_space(2.0);

        if self.lib.tab != LibTab::Files {
            self.filter_chips(ui);
        }
        ui.add_space(6.0);

        self.section_header(ui, w);

        // The preset list.
        let rows = self.rows();
        let current = self.doc.as_ref().map(|d| d.source.clone());
        let flash = self.lib.flash;
        let mut area =
            ScrollArea::vertical().id_salt(("liblist", self.lib.tab as u8)).auto_shrink([false, false]);
        if let Some(slot) = self.lib.scroll_to.take()
            && let Some(i) = rows.iter().position(|r| r.source == Source::User(slot))
        {
            let target = i as f32 * (ROW_H + 2.0) - 120.0;
            area = area.vertical_scroll_offset(target.max(0.0));
        }
        if rows.is_empty() {
            self.empty_list(ui);
            return;
        }
        let now = self.now();
        area.show_rows(ui, ROW_H + 2.0, rows.len(), |ui, range| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for i in range {
                let row = &rows[i];
                let selected = current.as_ref() == Some(&row.source);
                let cursor = matches!(row.source, Source::User(n) if self.lib.cursor == Some(n));
                let flashing = flash.is_some_and(|(s, t0)| row.source == Source::User(s) && now - t0 < 1.2);
                let edited = self.is_edited(&row.source);
                self.row(ui, row, selected, edited, cursor || flashing);
            }
        });
        if flash.is_some_and(|(_, t0)| now - t0 < 1.2) {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
        }
    }

    fn search_field(&mut self, ui: &mut Ui, w: f32) {
        let t = p();
        let (r, _) = ui.allocate_exact_size(vec2(w, 34.0), Sense::hover());
        let id = Id::unique("libsearch");
        let focused = ui.memory(|m| m.has_focus(id));
        ui.painter().rect_filled(r, 8.0, t.inset);
        ui.painter().rect_stroke(
            r,
            8.0,
            if focused { Stroke::new(2.0, t.accent) } else { Stroke::new(1.0, t.line) },
            StrokeKind::Inside,
        );
        icon::paint(
            ui.painter(),
            "search",
            Rect::from_center_size(pos2(r.left() + 18.0, r.center().y), Vec2::splat(16.0)),
            t.tertiary,
            1.4,
        );
        let hint_r = chip(
            ui.painter(),
            pos2(r.right() - 8.0, r.center().y),
            Align2::RIGHT_CENTER,
            "Ctrl F",
            theme::mono(400, 10.0),
            t.tertiary,
            Color32::TRANSPARENT,
            Some(t.line),
            vec2(5.0, 2.0),
            4.0,
        );
        let edit_r = Rect::from_min_max(
            pos2(r.left() + 32.0, r.top() + 4.0),
            pos2(hint_r.left() - 6.0, r.bottom() - 4.0),
        );
        let hint = self.search_hint();
        let te = TextEdit::singleline(&mut self.lib.search)
            .id(id)
            .frame(egui::Frame::NONE)
            .hint_text(theme::rt(hint, theme::ui(400, 13.0), t.tertiary))
            .font(theme::ui(400, 13.0))
            .text_color(t.hi)
            .align(Align2::LEFT_CENTER)
            .desired_width(edit_r.width());
        let resp = ui.put(edit_r, te);
        if self.lib.focus_search {
            resp.request_focus();
            self.lib.focus_search = false;
        }
        if resp.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.lib.search.clear();
            resp.surrender_focus();
        }
    }

    /// The search field's hint. The Files tab counts files, because a bank's presets are known
    /// only once it is opened.
    fn search_hint(&self) -> String {
        match self.lib.tab {
            LibTab::Files => format!("Search {}", crate::fmt::count(self.lib.files.len(), "file")),
            _ => format!("Search {}", crate::fmt::count(SLOTS, "preset")),
        }
    }

    fn filter_chips(&mut self, ui: &mut Ui) {
        let t = p();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            let f = self.lib.filter.clone();
            let all_active = f == Default::default();
            if filter_chip(ui, "All", all_active).clicked() {
                self.lib.filter = Default::default();
            }
            let amp_label = f.amp.clone().map_or("Amp ▾".to_owned(), |a| format!("{a} ▾"));
            let r = filter_chip(ui, &amp_label, f.amp.is_some());
            egui::Popup::menu(&r).show(|ui| {
                let amps = self.amps_present();
                if ui.selectable_label(f.amp.is_none(), "Any amp").clicked() {
                    self.lib.filter.amp = None;
                }
                for a in amps {
                    if ui.selectable_label(f.amp.as_deref() == Some(a.as_str()), &a).clicked() {
                        self.lib.filter.amp = Some(a);
                    }
                }
            });
            let eff_label = f
                .effect
                .clone()
                .map_or("Effect ▾".to_owned(), |e| format!("{} ▾", theme::family_label(&e)));
            let r = filter_chip(ui, &eff_label, f.effect.is_some());
            egui::Popup::menu(&r).show(|ui| {
                if ui.selectable_label(f.effect.is_none(), "Any effect").clicked() {
                    self.lib.filter.effect = None;
                }
                for b in ["wah", "compressor", "distortion", "eq", "gate", "mod", "delay", "reverb"] {
                    let resp = ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                        ui.painter().rect_filled(r, 3.0, t.family(b));
                        ui.selectable_label(f.effect.as_deref() == Some(b), theme::family_label(b))
                    });
                    if resp.inner.clicked() {
                        self.lib.filter.effect = Some(b.to_owned());
                    }
                }
            });
            if filter_chip(ui, "Edited", f.edited).clicked() {
                self.lib.filter.edited = !self.lib.filter.edited;
            }
        });
    }

    fn section_header(&mut self, ui: &mut Ui, w: f32) {
        let t = p();
        let (r, header) = ui.allocate_exact_size(vec2(w, 22.0), Sense::click());
        let pt = ui.painter();
        let (label, bank) = match self.lib.tab {
            LibTab::Device => ("USER 1–99", Some(&self.lib.user)),
            LibTab::Factory => ("FACTORY 1–99", Some(&self.lib.factory)),
            LibTab::Files => ("FILES", None),
        };
        controls::caps(pt, pos2(r.left(), r.center().y), Align2::LEFT_CENTER, label, t.tertiary);
        if let Some(bank) = bank {
            let status = |text: &str, color| {
                controls::caps(pt, pos2(r.right(), r.center().y), Align2::RIGHT_CENTER, text, color);
            };
            // Show progress only for reads the user waits on, such as empty slots or a full
            // re-read. The background check of the saved copy updates changed rows quietly.
            let all = self.lib.tab == LibTab::Device && self.lib.reading_all;
            let done = if all {
                bank.iter().filter(|s| s.done()).count()
            } else {
                bank.iter().filter(|s| s.known()).count()
            };
            let reading = all || bank.iter().any(|s| s.requested && !s.known());
            if self.is_ready() && !reading && done == SLOTS {
                status(&format!("{done} / {SLOTS} READ"), t.on);
            } else if reading && self.is_ready() {
                status(&format!("READING {done} / {SLOTS}"), t.signal);
                let bar = Rect::from_min_size(pos2(r.left(), r.bottom()), vec2(w, 2.0));
                pt.rect_filled(bar, 1.0, t.bg3);
                pt.rect_filled(
                    Rect::from_min_size(bar.min, vec2(w * done as f32 / SLOTS as f32, 2.0)),
                    1.0,
                    t.signal,
                );
            } else if !self.is_ready() && bank.iter().any(|s| s.preset.is_some()) {
                // These rows come from the saved copy of the bank.
                status("CONNECT TO REFRESH", t.lo);
            }
        }
        // The header's context menu reads the bank from the unit again.
        let ready = self.is_ready();
        header.context_menu(|ui| match self.lib.tab {
            LibTab::Device => {
                if ui.add_enabled(ready, egui::Button::new("Read all user presets again")).clicked() {
                    self.read_user_bank_again();
                }
            }
            LibTab::Factory => {
                if ui.add_enabled(ready, egui::Button::new("Reload factory presets")).clicked() {
                    self.reload_factory_bank();
                }
            }
            LibTab::Files => ui.close(),
        });
        ui.add_space(4.0);
        if self.lib.tab == LibTab::Files {
            self.folder_row(ui, w);
        }
    }

    fn folder_row(&mut self, ui: &mut Ui, w: f32) {
        let t = p();
        if !self.lib.files_scanned {
            self.scan_files();
        }
        let (r, resp) = ui.allocate_exact_size(vec2(w, 32.0), Sense::click());
        let pt = ui.painter();
        pt.rect_filled(r, 8.0, if resp.hovered() { t.bg2 } else { t.inset });
        pt.rect_stroke(r, 8.0, Stroke::new(1.0, t.line), StrokeKind::Inside);
        icon::paint(
            pt,
            "folder",
            Rect::from_center_size(pos2(r.left() + 16.0, r.center().y), Vec2::splat(16.0)),
            t.mid,
            1.4,
        );
        let dir = self.lib.files_dir.to_string_lossy().into_owned();
        let shown = theme::ellipsize(pt, &dir, theme::ui(400, 12.0), w - 40.0);
        theme::text(
            pt,
            pos2(r.left() + 30.0, r.center().y),
            Align2::LEFT_CENTER,
            shown,
            theme::ui(400, 12.0),
            t.mid,
        );
        if resp.tip("Open another folder").on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.open_file_dialog(crate::file_dialog::Purpose::OpenFolder);
        }
        ui.add_space(4.0);
    }

    /// List the preset and bank files in the Files tab's folder, sorted by name.
    fn scan_files(&mut self) {
        self.lib.files_scanned = true;
        let mut out = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&self.lib.files_dir) {
            for e in rd.flatten() {
                let path = e.path();
                let ext = path.extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase();
                if ext == "rp360p" || ext == "rp360b" {
                    out.push(crate::app::FileEntry {
                        name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                        is_bank: ext == "rp360b",
                        path,
                    });
                }
            }
        }
        out.sort_by_key(|f| f.name.to_lowercase());
        self.lib.files = out;
        self.refresh_file_previews();
    }

    fn row_preset<'a>(&'a self, row: &'a Row) -> Option<&'a DevicePreset> {
        match &row.preset {
            RowPreset::None => None,
            RowPreset::Slot => match row.source {
                Source::User(n) => self.lib.user[n].preset.as_ref(),
                Source::Factory(n) => self.lib.factory[n].preset.as_ref(),
                _ => None,
            },
            RowPreset::File => match &row.source {
                Source::File(path, None) => self.lib.summaries.files.get(Path::new(path))?.preset.as_ref(),
                Source::File(path, Some(i)) => {
                    self.lib.expanded.iter().find(|(p, _)| p.as_os_str() == path.as_str())?.1.get(*i)
                }
                _ => None,
            },
        }
    }

    fn amps_present(&self) -> Vec<String> {
        let mut v: Vec<String> =
            self.lib.summaries.user.iter().flatten().flat_map(|s| s.amps.iter().cloned()).collect();
        v.sort();
        v.dedup();
        v
    }

    /// Whether a slot passes the filters and the search text `q`, trimmed and lower-cased.
    fn matches(&self, q: &str, sum: &SlotSummary, source: &Source) -> bool {
        let f = &self.lib.filter;
        if f.edited && !self.is_edited(source) {
            return false;
        }
        if let Some(a) = &f.amp
            && !sum.amps.iter().any(|m| m == a)
        {
            return false;
        }
        if let Some(b) = &f.effect
            && !sum.dots.iter().any(|(block, on)| block == b && *on)
        {
            return false;
        }
        if q.is_empty() {
            return true;
        }
        sum.name_lc.contains(q) || sum.models_lc.iter().any(|m| m.contains(q))
    }

    fn rows(&self) -> Vec<Row> {
        match self.lib.tab {
            LibTab::Device | LibTab::Factory => {
                let (bank, factory) = if self.lib.tab == LibTab::Device {
                    (&self.lib.user, false)
                } else {
                    (&self.lib.factory, true)
                };
                if !bank.iter().any(|s| s.requested || s.done() || s.preset.is_some()) {
                    return Vec::new();
                }
                let q = self.lib.search.trim().to_lowercase();
                let filtering = !q.is_empty() || self.lib.filter != Default::default();
                (0..SLOTS)
                    .filter_map(|n| {
                        let s = &bank[n];
                        let source = if factory { Source::Factory(n) } else { Source::User(n) };
                        if filtering
                            && !self.slot_summary(&source).is_some_and(|sum| self.matches(&q, sum, &source))
                        {
                            return None;
                        }
                        Some(Row {
                            source,
                            slot_text: format!("{:02}", n + 1),
                            name: s.name.clone(),
                            preset: if s.preset.is_some() { RowPreset::Slot } else { RowPreset::None },
                            error: s.error.clone(),
                            // A saved copy that is being checked shows without a shimmer.
                            loading: s.requested && !s.done() && s.preset.is_none(),
                            bank_header: None,
                        })
                    })
                    .collect()
            }
            LibTab::Files => {
                let q = self.lib.search.trim().to_lowercase();
                let hit = |name: &str| q.is_empty() || name.to_lowercase().contains(&q);
                let mut out = Vec::new();
                for f in &self.lib.files {
                    let path = f.path.to_string_lossy().into_owned();
                    if f.is_bank {
                        let expanded = self.lib.expanded.iter().find(|(p, _)| *p == f.path);
                        // A bank whose name matches shows all its presets. Otherwise it shows the
                        // presets that match, and stays hidden when none does or it is collapsed.
                        let bank_hit = hit(&f.name);
                        let presets: Vec<(usize, String)> = expanded
                            .map(|(_, v)| v.as_slice())
                            .unwrap_or_default()
                            .iter()
                            .enumerate()
                            .map(|(i, pr)| (i, pr.name().unwrap_or("").to_owned()))
                            .filter(|(_, name)| bank_hit || hit(name))
                            .collect();
                        if !bank_hit && presets.is_empty() {
                            continue;
                        }
                        out.push(Row {
                            source: Source::File(path.clone(), None),
                            slot_text: if expanded.is_some() { "▾".into() } else { "▸".into() },
                            name: Some(f.name.clone()),
                            preset: RowPreset::None,
                            error: None,
                            loading: false,
                            bank_header: Some((f.path.clone(), expanded.is_some())),
                        });
                        for (i, name) in presets {
                            out.push(Row {
                                source: Source::File(path.clone(), Some(i)),
                                slot_text: format!("{:02}", i + 1),
                                name: Some(name),
                                preset: RowPreset::File,
                                error: None,
                                loading: false,
                                bank_header: None,
                            });
                        }
                    } else {
                        if !hit(&f.name) {
                            continue;
                        }
                        let read = self.lib.summaries.files.get(&f.path).is_some_and(|c| c.preset.is_some());
                        out.push(Row {
                            source: Source::File(path, None),
                            slot_text: "·".into(),
                            name: Some(f.name.trim_end_matches(".rp360p").to_owned()),
                            preset: if read { RowPreset::File } else { RowPreset::None },
                            error: None,
                            loading: false,
                            bank_header: None,
                        });
                    }
                }
                out
            }
        }
    }

    /// Draws one library row with its marks and tooltip, and handles its clicks.
    fn row(&mut self, ui: &mut Ui, row: &Row, selected: bool, dirty: bool, highlight: bool) {
        let t = p();
        let w = ui.available_width();
        let (r, resp) = ui.allocate_exact_size(vec2(w, ROW_H), Sense::click());
        // Bank rows already read stay visible, dimmed, while no unit is connected.
        let stale = !self.is_ready() && matches!(row.source, Source::User(_) | Source::Factory(_));
        let mut pt = ui.painter().clone();
        if stale {
            pt.multiply_opacity(0.6);
        }
        if selected {
            pt.rect_filled(r, 8.0, t.accent_tint);
            pt.rect_stroke(r, 8.0, Stroke::new(1.0, t.accent_ring), StrokeKind::Inside);
        } else if resp.hovered() || highlight {
            pt.rect_filled(r, 8.0, t.bg2);
        }
        if highlight && !selected {
            pt.rect_stroke(r, 8.0, Stroke::new(1.0, t.line), StrokeKind::Inside);
        }
        let x0 = r.left() + 10.0;
        let slot_col = if row.error.is_some() {
            t.danger
        } else if selected {
            t.accent_light
        } else {
            t.tertiary
        };
        theme::text(
            &pt,
            pos2(x0, r.center().y),
            Align2::LEFT_CENTER,
            &row.slot_text,
            theme::mono(600, 12.0),
            slot_col,
        );
        let nx = x0 + 32.0;
        let right_reserved =
            14.0 + if dirty { 14.0 } else { 0.0 } + if row.error.is_some() { 18.0 } else { 0.0 };
        let name_w = r.right() - right_reserved - nx;
        let sum: Option<&SlotSummary> =
            if row.preset.is_some() { self.slot_summary(&row.source) } else { None };
        if row.loading && row.name.is_none() {
            // A shimmer stands in for the name while it loads.
            let phase = ((self.now() / 1.2).fract()) as f32;
            let bar = Rect::from_min_size(pos2(nx, r.center().y - 5.0), vec2(name_w * 0.6, 10.0));
            pt.rect_filled(
                bar,
                5.0,
                theme::mix(t.bg3, t.bg2, (phase * std::f32::consts::TAU).sin() * 0.5 + 0.5),
            );
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
        } else {
            let has_dots = row.preset.is_some() && row.bank_header.is_none();
            let ny = if has_dots { r.center().y - 6.0 } else { r.center().y };
            match row.name.as_deref() {
                Some(n) if !n.trim().is_empty() => {
                    let font = theme::ui(if row.bank_header.is_some() { 600 } else { 500 }, 13.0);
                    let s = theme::ellipsize(&pt, n, font.clone(), name_w);
                    theme::text(&pt, pos2(nx, ny), Align2::LEFT_CENTER, s, font, t.hi);
                }
                _ => {
                    let font = theme::ui(400, 13.0);
                    let g = pt.layout_job(egui::text::LayoutJob::single_section(
                        "— empty —".into(),
                        egui::TextFormat {
                            font_id: font,
                            color: t.tertiary,
                            italics: true,
                            ..Default::default()
                        },
                    ));
                    pt.galley(pos2(nx, ny - g.size().y / 2.0), g, t.tertiary);
                }
            }
            if has_dots && let Some(sum) = sum {
                let mut x = nx;
                let y = r.center().y + 8.0;
                for (b, on) in &sum.dots {
                    let mut c = t.family(b);
                    if !on {
                        c = alpha(c, 0.28);
                    }
                    pt.rect_filled(Rect::from_min_size(pos2(x, y - 3.5), Vec2::splat(7.0)), 2.0, c);
                    x += 10.0;
                }
            }
        }
        let mut rx = r.right() - 10.0;
        if dirty {
            controls::dot(&pt, pos2(rx - 3.5, r.center().y), 7.0, t.warn, true);
            rx -= 16.0;
        }
        if row.error.is_some() {
            icon::paint(
                &pt,
                "error",
                Rect::from_center_size(pos2(rx - 7.0, r.center().y), Vec2::splat(14.0)),
                t.danger,
                1.4,
            );
        }

        let mut resp = resp;
        if let Some(err) = &row.error {
            resp = resp.tip(format!("Read failed: {err}"));
        } else if row.preset.is_some()
            && let Some(sum) = sum
        {
            resp = resp.tip(sum.tooltip.as_str());
        }
        self.row_actions(&resp, row);
    }

    /// What a click, a double-click and the context menu on a library row do.
    fn row_actions(&mut self, resp: &egui::Response, row: &Row) {
        if resp.clicked() {
            if let Some((path, expanded)) = &row.bank_header {
                if *expanded {
                    self.lib.expanded.retain(|(p, _)| p != path);
                } else {
                    self.act(Action::OpenPath(path.to_string_lossy().into_owned()));
                }
            } else if row.preset.is_some() {
                if let Source::User(n) = row.source {
                    self.lib.cursor = Some(n);
                }
                self.act(Action::Open(row.source.clone()));
            }
        }
        if resp.double_clicked() && matches!(row.source, Source::User(_)) {
            self.rename_row(row.source.clone(), row.name.clone().unwrap_or_default());
        }
        let src = row.source.clone();
        let has_preset = row.preset.is_some();
        resp.context_menu(|ui| {
            if ui.add_enabled(has_preset && self.is_ready(), egui::Button::new("Load to device")).clicked() {
                self.load_row(src.clone());
            }
            if ui.add_enabled(has_preset, egui::Button::new("Open in editor")).clicked() {
                self.act(Action::Open(src.clone()));
            }
            if ui.add_enabled(has_preset, egui::Button::new("Copy")).clicked() {
                // Copy the preset as it stands, including unsaved edits.
                self.clipboard = self.current_preset(&src).or_else(|| self.row_preset(row).cloned());
            }
            if matches!(src, Source::User(_))
                && ui.add_enabled(has_preset, egui::Button::new("Rename")).clicked()
            {
                self.rename_row(src.clone(), row.name.clone().unwrap_or_default());
            }
            if ui.add_enabled(has_preset, egui::Button::new("Export as file…")).clicked() {
                self.ask_export(src.clone(), row.name.as_deref().unwrap_or(""));
            }
        });
    }

    fn empty_list(&mut self, ui: &mut Ui) {
        let t = p();
        ui.add_space(24.0);
        let filtering = !self.lib.search.trim().is_empty() || self.lib.filter != Default::default();
        ui.vertical_centered(|ui| {
            let (title, body) = match self.lib.tab {
                _ if filtering => (
                    "No matching presets",
                    "Nothing matches the search or filters. Press Esc in the search box to clear it.",
                ),
                LibTab::Device if self.is_ready() => {
                    ("Reading presets…", "The user bank appears here as it is read.")
                }
                LibTab::Device => ("No device presets yet", "Connect the unit to read its 99 user presets."),
                LibTab::Factory if self.is_ready() => ("Reading factory bank…", ""),
                LibTab::Factory => ("Factory bank", "Connect the unit to browse the factory presets."),
                LibTab::Files => {
                    ("No preset files here", "Pick a folder with .rp360p / .rp360b files, or save one.")
                }
            };
            ui.label(theme::rt(title, theme::ui(600, 13.0), t.mid));
            if !body.is_empty() {
                ui.label(theme::rt(body, theme::ui(400, 12.0), t.tertiary));
            }
        });
    }
}

fn filter_chip(ui: &mut Ui, text: &str, active: bool) -> egui::Response {
    let t = p();
    let font = theme::ui(600, 11.5);
    let tw = theme::text_width(ui.painter(), text, font.clone(), 0.0);
    let (r, resp) = ui.allocate_exact_size(vec2(tw + 20.0, 24.0), Sense::click());
    let pt = ui.painter();
    if active {
        pt.rect_filled(r, 12.0, t.hi);
        theme::text(pt, r.center(), Align2::CENTER_CENTER, text, font, t.bg0);
    } else {
        if resp.hovered() {
            pt.rect_filled(r, 12.0, t.bg2);
        }
        pt.rect_stroke(r, 12.0, Stroke::new(1.0, t.line), StrokeKind::Inside);
        theme::text(pt, r.center(), Align2::CENTER_CENTER, text, font, t.mid);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use stompdeck_core::files;

    fn app_on(dir: &Path) -> EditorApp {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx);
        let mut app = EditorApp::new(&cc, None, None);
        app.splash = None;
        app.lib.files_dir = dir.to_path_buf();
        app.lib.tab = LibTab::Files;
        app
    }

    fn preset(name: &str, amp: &str) -> DevicePreset {
        DevicePreset::from_value(json!({
            "name": name,
            "fxc": {"0": {"ENABLE": 1, "fx": {"name": amp, "GAIN": 10}}}
        }))
        .unwrap()
    }

    fn temp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("stompdeck-library-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn names(app: &EditorApp) -> Vec<String> {
        app.rows().into_iter().filter_map(|r| r.name).collect()
    }

    /// Preset files are read when the folder is scanned and not again while the list is drawn. A
    /// rescan reads only files whose time or size changed.
    #[test]
    fn files_are_read_on_scan_not_per_frame() {
        let dir = temp("cache");
        let alpha = dir.join("Alpha.rp360p");
        files::write_preset_file(&alpha, &preset("Alpha", "amp.BRIT")).unwrap();
        files::write_preset_file(dir.join("Beta.rp360p"), &preset("Beta", "amp.USA")).unwrap();
        let mut app = app_on(&dir);
        app.scan_files();
        let rows = app.rows();
        assert_eq!(rows.len(), 2);
        let first = &rows[0];
        assert!(matches!(first.preset, RowPreset::File));
        assert!(app.row_preset(first).is_some_and(|p| p.name() == Some("Alpha")));
        assert!(app.slot_summary(&first.source).is_some());

        // Drawing reads nothing: the rows keep what the scan read even with the file gone.
        std::fs::remove_file(&alpha).unwrap();
        let rows = app.rows();
        assert!(app.row_preset(&rows[0]).is_some_and(|p| p.name() == Some("Alpha")));

        // A rescan forgets the deleted file and reads nothing that did not change.
        app.scan_files();
        assert_eq!(names(&app), ["Beta"]);
        assert_eq!(app.refresh_file_previews(), 0);

        // A changed file is read again on the next rescan.
        files::write_preset_file(&alpha, &preset("Alpha", "amp.ACOUSTIC 1")).unwrap();
        app.scan_files();
        assert_eq!(names(&app), ["Alpha", "Beta"]);
        let rows = app.rows();
        let sum = app.slot_summary(&rows[0].source).unwrap();
        assert_eq!(sum.sig[0].1.as_deref(), Some("amp.ACOUSTIC 1"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The search hides a bank file that does not match, collapsed or not. A bank whose name
    /// matches shows all its presets, and an expanded bank shows only the presets that match.
    #[test]
    fn search_hides_banks_that_do_not_match() {
        let dir = temp("search");
        let bank = dir.join("Gig.rp360b");
        files::write_backup_file(&bank, &[preset("Lead", "amp.BRIT"), preset("Clean", "amp.USA")]).unwrap();
        files::write_backup_file(dir.join("Other.rp360b"), &[preset("Solo", "amp.BRIT")]).unwrap();
        let mut app = app_on(&dir);
        app.scan_files();
        assert_eq!(names(&app), ["Gig.rp360b", "Other.rp360b"]);

        app.lib.search = "lead".into();
        assert!(names(&app).is_empty(), "collapsed banks without a match are hidden");

        app.lib.expanded.push((bank.clone(), files::read_backup_file(&bank).unwrap()));
        app.refresh_bank_file_summaries();
        assert_eq!(names(&app), ["Gig.rp360b", "Lead"]);
        let rows = app.rows();
        assert!(app.slot_summary(&rows[1].source).is_some(), "expanded presets have summaries");

        app.lib.search = "gig".into();
        assert_eq!(names(&app), ["Gig.rp360b", "Lead", "Clean"]);
        app.lib.search = "other".into();
        assert_eq!(names(&app), ["Other.rp360b"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The search hint counts the bank's presets, or the files in the Files tab.
    #[test]
    fn search_hint_counts_what_the_tab_lists() {
        let dir = temp("hint");
        files::write_backup_file(dir.join("Gig.rp360b"), &[preset("Lead", "amp.BRIT")]).unwrap();
        let mut app = app_on(&dir);
        app.scan_files();
        assert_eq!(app.search_hint(), "Search 1 file");
        files::write_preset_file(dir.join("Solo.rp360p"), &preset("Solo", "amp.USA")).unwrap();
        app.scan_files();
        assert_eq!(app.search_hint(), "Search 2 files");
        app.lib.tab = LibTab::Device;
        assert_eq!(app.search_hint(), "Search 99 presets");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
