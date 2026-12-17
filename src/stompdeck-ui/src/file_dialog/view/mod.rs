// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — how the file dialog looks
// Copyright (C) 2026 Micca Dev
//
// Draws the file dialog in the app's theme, turns keys and clicks into calls on its state and lets
// the user resize the window.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

mod footer;
mod list;
mod sidebar;

use super::Mode;
use super::fs::PlaceIcon;
use super::names;
use super::state::{FileDialog, Focus, Key, MIN_SIZE};
use crate::theme::{self, hex, p};
use crate::widgets::icon;
use eframe::egui::{
    self, Align2, Color32, Context, CursorIcon, Frame, Id, Key as EKey, Margin, Modal, Modifiers, Painter,
    Rect, Response, Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2, pos2, vec2,
};

// Colours used only by the dialog.
const SIDEBAR_BG: &str = "#101218";
const SIDE_TEXT: &str = "#C9CED8";
const FOLDER_AMBER: &str = "#E7B35C";

// Sizes in points.
const TITLE_H: f32 = 44.0;
const TOOLBAR_H: f32 = 48.0;
const FOOTER_H: f32 = 100.0;
const SIDEBAR_W: f32 = 196.0;
const HEADER_H: f32 = 30.0;
const ROW_H: f32 = 30.0;
/// Distance between rows, which is the row height plus a 1-point gap.
const ROW_PITCH: f32 = 31.0;
const COL_DATE: f32 = 140.0;
const COL_TYPE: f32 = 110.0;
const COL_SIZE: f32 = 70.0;
const COL_GAP: f32 = 12.0;
const SEARCH_W: f32 = 190.0;
const NAME_FIELD_W: f32 = 420.0;
const FOLDER_FIELD_W: f32 = 560.0;
const FILTER_W: f32 = 250.0;
/// A slow listing shows the spinner after this long.
const SPINNER_AFTER: f32 = 0.15;

// Glyphs that are not in the icon set, as SVG path data on the 24-unit grid.
const UP: &str = "M12 19V5M5 12l7-7 7 7";
const FOLDER: &str = "M3 6.5A1.5 1.5 0 0 1 4.5 5H9l2 2.5h8.5A1.5 1.5 0 0 1 21 9v8.5a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 17.5z";
const NEW_FOLDER: &str = "M3 6.5A1.5 1.5 0 0 1 4.5 5H9l2 2.5h8.5A1.5 1.5 0 0 1 21 9v8.5a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 17.5zM12 11v5M9.5 13.5h5";
const STAR: &str = "M12 4l2.4 5 5.6.8-4 3.9.9 5.5L12 16.6 7.1 19.2 8 13.7 4 9.8l5.6-.8z";
const DESKTOP: &str = "M5 4h14a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2zM8 20h8M12 16v4";
const DOC: &str = "M7 3h7l5 5v13H7zM14 3v5h5";
const DOWNLOAD: &str = "M12 4v11M7 10l5 5 5-5M5 20h14";
const MUSIC: &str =
    "M9 18V5l10-2v13M4 18a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0-5 0M14 16a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0-5 0";
const DRIVE: &str = "M5 7h14a2 2 0 0 1 2 2v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V9a2 2 0 0 1 2-2zM7 13h.01M11 13h6";
const CLOCK: &str = "M4 12a8 8 0 1 0 16 0a8 8 0 1 0-16 0M12 8v4l3 2";
const WARN: &str = "M12 4l9 16H3zM12 10v4M12 17h.01";

fn id(s: &str) -> Id {
    Id::unique(("file_dialog", s))
}

fn place_glyph(icon: PlaceIcon) -> &'static str {
    match icon {
        PlaceIcon::Default => STAR,
        PlaceIcon::Desktop => DESKTOP,
        PlaceIcon::Documents => DOC,
        PlaceIcon::Downloads => DOWNLOAD,
        PlaceIcon::Music => MUSIC,
        PlaceIcon::Drive | PlaceIcon::Cloud => DRIVE,
        PlaceIcon::Recent => CLOCK,
    }
}

/// Labels a button for screen readers. Tests find buttons by this label.
fn labelled(resp: &Response, label: &str, enabled: bool) {
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
}

/// A square toolbar button with a glyph.
fn tool_button(ui: &mut Ui, rect: Rect, name: &str, glyph: Glyph, enabled: bool) -> Response {
    let t = p();
    let resp = ui.interact(rect, id(name), if enabled { Sense::click() } else { Sense::hover() });
    labelled(&resp, name, enabled);
    let pt = ui.painter();
    if enabled && resp.hovered() {
        pt.rect_filled(rect, 7.0, Color32::from_white_alpha(10));
    }
    pt.rect_stroke(rect, 7.0, Stroke::new(1.0, t.line), StrokeKind::Inside);
    let col = if enabled { hex(SIDE_TEXT) } else { t.disabled };
    glyph.paint(pt, Rect::from_center_size(rect.center(), Vec2::splat(15.0)), col);
    resp.on_hover_text(name)
}

/// An icon from the icon set or an inline path.
#[derive(Clone, Copy)]
enum Glyph {
    Set(&'static str),
    Path(&'static str),
}

impl Glyph {
    fn paint(self, pt: &Painter, r: Rect, col: Color32) {
        match self {
            Glyph::Set(n) => icon::paint(pt, n, r, col, 1.9 * r.width() / 24.0),
            Glyph::Path(d) => icon::paint_path(pt, d, r, col, 1.9 * r.width() / 24.0),
        }
    }
}

/// Selects the first `chars` characters of field `id`, or all of them for `None`.
fn select_text(ctx: &Context, id: Id, text: &str, chars: Option<usize>) {
    let mut st = TextEdit::load_state(ctx, id).unwrap_or_default();
    let n = chars.unwrap_or_else(|| text.chars().count());
    st.cursor.set_char_range(Some(egui::text::CCursorRange::two(
        egui::text::CCursor::new(0),
        egui::text::CCursor::new(n),
    )));
    TextEdit::store_state(ctx, id, st);
}

impl FileDialog {
    /// Draws the dialog for this frame. `result` is set when it is done.
    pub fn show(&mut self, ctx: &Context) {
        self.poll();
        if self.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        }
        let now = ctx.input(|i| i.time);
        for k in self.read_keys(ctx) {
            self.key(k, now);
        }
        let screen = ctx.content_rect();
        let max = (screen.size() - Vec2::splat(24.0)).max(vec2(MIN_SIZE[0], MIN_SIZE[1]));
        let size = vec2(self.size[0], self.size[1]).max(vec2(MIN_SIZE[0], MIN_SIZE[1])).min(max);
        let modal = Modal::new(id("modal").with(self.purpose.key()))
            .backdrop_color(crate::overlays::BACKDROP)
            .frame(Frame::NONE);
        modal.show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            self.window(ui, rect);
        });
        self.apply_focus(ctx);
    }

    /// The dialog's keys, taken from egui before its fields see them.
    fn read_keys(&mut self, ctx: &Context) -> Vec<Key> {
        let f = self.focus;
        let replace = self.replace.is_some();
        // Esc closes an open drop-down first.
        let menu_open = egui::Popup::is_any_open(ctx);
        let mut keys = Vec::new();
        ctx.input_mut(|i| {
            let mut take = |m: Modifiers, k: EKey, key: Key| {
                if i.consume_key(m, k) {
                    keys.push(key);
                }
            };
            // Alt combinations go first, because matching the plain keys ignores an extra Alt.
            take(Modifiers::ALT, EKey::ArrowUp, Key::AltUp);
            take(Modifiers::ALT, EKey::ArrowLeft, Key::AltLeft);
            take(Modifiers::ALT, EKey::ArrowRight, Key::AltRight);
            take(Modifiers::COMMAND | Modifiers::SHIFT, EKey::N, Key::CtrlShiftN);
            take(Modifiers::COMMAND, EKey::L, Key::CtrlL);
            take(Modifiers::COMMAND, EKey::F, Key::CtrlF);
            take(Modifiers::NONE, EKey::F4, Key::F4);
            take(Modifiers::NONE, EKey::F2, Key::F2);
            if !menu_open {
                take(Modifiers::NONE, EKey::Escape, Key::Esc);
            }
            take(Modifiers::NONE, EKey::Enter, Key::Enter);
            if f == Focus::Address {
                take(Modifiers::NONE, EKey::Tab, Key::Tab);
            }
            if matches!(f, Focus::List | Focus::Name) || replace {
                take(Modifiers::NONE, EKey::ArrowUp, Key::Up);
                take(Modifiers::NONE, EKey::ArrowDown, Key::Down);
                take(Modifiers::NONE, EKey::PageUp, Key::PageUp);
                take(Modifiers::NONE, EKey::PageDown, Key::PageDown);
            }
            if f == Focus::List {
                take(Modifiers::NONE, EKey::Home, Key::Home);
                take(Modifiers::NONE, EKey::End, Key::End);
                take(Modifiers::NONE, EKey::Backspace, Key::Backspace);
                take(Modifiers::NONE, EKey::Delete, Key::Delete);
                // Letters typed while the list has the keys go to type-ahead.
                i.events.retain(|e| match e {
                    egui::Event::Text(s) => {
                        keys.extend(s.chars().map(Key::Char));
                        false
                    }
                    _ => true,
                });
            }
        });
        keys
    }

    /// Move egui's keyboard focus where the state asks, and read back where it is.
    fn apply_focus(&mut self, ctx: &Context) {
        let fields = [
            (Focus::Name, id("name")),
            (Focus::Address, id("address")),
            (Focus::Search, id("search")),
            (Focus::Rename, id("rename")),
        ];
        if let Some(want) = self.focus_request.take() {
            self.focus = want;
            match fields.iter().find(|(f, _)| *f == want) {
                Some((_, fid)) => {
                    ctx.memory_mut(|m| m.request_focus(*fid));
                    match want {
                        Focus::Address => select_text(ctx, *fid, self.address.as_deref().unwrap_or(""), None),
                        Focus::Rename => {
                            let text = self.rename.as_ref().map(|r| r.text.clone()).unwrap_or_default();
                            select_text(ctx, *fid, &text, Some(stem_chars(&text)));
                        }
                        Focus::Name => select_text(ctx, *fid, &self.name, Some(stem_chars(&self.name))),
                        _ => {}
                    }
                }
                None => ctx.memory_mut(|m| {
                    if let Some(f) = m.focused() {
                        m.surrender_focus(f);
                    }
                }),
            }
            return;
        }
        let focused = ctx.memory(|m| m.focused());
        if let Some((f, _)) = fields.iter().find(|(_, fid)| Some(*fid) == focused) {
            self.focus = *f;
        } else if self.focus != Focus::List {
            // A field lost the keys to a click elsewhere, so the list takes them.
            if self.focus == Focus::Address {
                self.address = None;
            }
            if self.focus == Focus::Rename {
                self.commit_rename();
            }
            self.focus = Focus::List;
        }
    }

    fn window(&mut self, ui: &mut Ui, rect: Rect) {
        let t = p();
        let pt = ui.painter().clone();
        crate::paint::shadow(&pt, rect, 12.0, 24.0, 60.0, 0.0, Color32::from_black_alpha(153));
        pt.rect_filled(rect, 12.0, t.bg1);
        let title = Rect::from_min_size(rect.min, vec2(rect.width(), TITLE_H));
        let toolbar = Rect::from_min_size(pos2(rect.left(), title.bottom()), vec2(rect.width(), TOOLBAR_H));
        let footer = Rect::from_min_max(pos2(rect.left(), rect.bottom() - FOOTER_H), rect.max);
        let body = Rect::from_min_max(pos2(rect.left(), toolbar.bottom()), pos2(rect.right(), footer.top()));
        let sidebar = Rect::from_min_size(body.min, vec2(SIDEBAR_W, body.height()));
        let list = Rect::from_min_max(pos2(sidebar.right(), body.top()), body.max);
        // Sidebar and footer backgrounds, inside the card's rounded corners.
        pt.rect_filled(sidebar, 0.0, hex(SIDEBAR_BG));
        pt.rect_filled(footer, egui::CornerRadius { sw: 12, se: 12, ..Default::default() }, hex(SIDEBAR_BG));
        for y in [title.bottom(), toolbar.bottom(), footer.top()] {
            pt.hline(rect.x_range(), y - 0.5, Stroke::new(1.0, t.line_row));
        }
        pt.vline(sidebar.right() - 0.5, sidebar.y_range(), Stroke::new(1.0, t.line_row));

        self.title_strip(ui, title);
        self.toolbar(ui, toolbar);
        self.sidebar(ui, sidebar);
        self.list(ui, list);
        self.footer(ui, footer);
        self.resize_grips(ui, rect);
        pt.rect_stroke(rect, 12.0, Stroke::new(1.0, t.line), StrokeKind::Inside);
        if self.replace.is_some() {
            self.replace_box(ui, rect);
        }
    }

    fn title_strip(&mut self, ui: &mut Ui, r: Rect) {
        let t = p();
        let pt = ui.painter();
        let mark = Rect::from_min_size(pos2(r.left() + 16.0, r.center().y - 9.0), Vec2::splat(18.0));
        stompdeck_look::brand::paint_app_mark(pt, mark);
        theme::text(
            pt,
            pos2(mark.right() + 10.0, r.center().y),
            Align2::LEFT_CENTER,
            self.purpose.title(),
            theme::ui(600, 13.0),
            t.hi,
        );
        let close =
            Rect::from_min_size(pos2(r.right() - 10.0 - 28.0, r.center().y - 14.0), Vec2::splat(28.0));
        let resp = ui.interact(close, id("close"), Sense::click());
        labelled(&resp, "Close", true);
        if resp.hovered() {
            ui.painter().rect_filled(close, 7.0, Color32::from_white_alpha(10));
        }
        icon::paint(ui.painter(), "close", close.shrink(7.0), t.mid, 1.6);
        if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.cancel();
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, r: Rect) {
        let y = r.center().y - 15.0;
        let mut x = r.left() + 12.0;
        let mut btn = |w: f32| {
            let b = Rect::from_min_size(pos2(x, y), vec2(w, 30.0));
            x += w + 8.0;
            b
        };
        let (b_back, b_fwd, b_up) = (btn(30.0), btn(30.0), btn(30.0));
        if tool_button(ui, b_back, "Back (Alt+Left)", Glyph::Set("chevron-left"), self.can_back()).clicked() {
            self.back();
        }
        if tool_button(ui, b_fwd, "Forward (Alt+Right)", Glyph::Set("chevron-right"), self.can_forward())
            .clicked()
        {
            self.forward();
        }
        if tool_button(ui, b_up, "Up (Alt+Up)", Glyph::Path(UP), self.can_up()).clicked() {
            self.up();
        }
        let search = Rect::from_min_size(pos2(r.right() - 12.0 - SEARCH_W, y), vec2(SEARCH_W, 30.0));
        let mut right = search.left() - 8.0;
        if self.mode() != Mode::Open {
            let w =
                22.0 + 15.0 + 7.0 + theme::text_width(ui.painter(), "New folder", theme::ui(500, 12.5), 0.0);
            let nf = Rect::from_min_size(pos2(right - w, y), vec2(w, 30.0));
            right = nf.left() - 8.0;
            self.new_folder_button(ui, nf);
        }
        let addr = Rect::from_min_max(pos2(x, y), pos2(right, y + 30.0));
        self.address_bar(ui, addr);
        self.search_box(ui, search);
    }

    fn new_folder_button(&mut self, ui: &mut Ui, r: Rect) {
        let t = p();
        let on = self.can_new_folder();
        let resp = ui.interact(r, id("new-folder"), if on { Sense::click() } else { Sense::hover() });
        labelled(&resp, "New folder", on);
        let mut pt = ui.painter().clone();
        if !on {
            pt.multiply_opacity(0.4);
        }
        if on && resp.hovered() {
            pt.rect_filled(r, 7.0, Color32::from_white_alpha(10));
        }
        pt.rect_stroke(r, 7.0, Stroke::new(1.0, t.line), StrokeKind::Inside);
        let ir = Rect::from_min_size(pos2(r.left() + 11.0, r.center().y - 7.5), Vec2::splat(15.0));
        Glyph::Path(NEW_FOLDER).paint(&pt, ir, hex(SIDE_TEXT));
        theme::text(
            &pt,
            pos2(ir.right() + 7.0, r.center().y),
            Align2::LEFT_CENTER,
            "New folder",
            theme::ui(500, 12.5),
            hex(SIDE_TEXT),
        );
        if resp.on_hover_text("New folder (Ctrl+Shift+N)").clicked() {
            self.new_folder();
        }
    }

    fn address_bar(&mut self, ui: &mut Ui, r: Rect) {
        let t = p();
        let bg = ui.interact(r, id("address-bar"), Sense::click());
        let pt = ui.painter().clone();
        pt.rect_filled(r, 7.0, t.inset);
        let editing = self.address.is_some();
        let ring = if editing { t.accent } else { t.line };
        pt.rect_stroke(r, 7.0, Stroke::new(1.0, ring), StrokeKind::Inside);
        let ir = Rect::from_min_size(pos2(r.left() + 6.0, r.center().y - 7.0), Vec2::splat(14.0));
        Glyph::Path(FOLDER).paint(&pt, ir, t.tertiary);
        let inner = Rect::from_min_max(pos2(ir.right() + 4.0, r.top()), pos2(r.right() - 6.0, r.bottom()));
        if let Some(text) = &mut self.address {
            let edit = TextEdit::singleline(text)
                .id(id("address"))
                .frame(Frame::NONE)
                .font(theme::ui(500, 12.5))
                .text_color(t.hi)
                .margin(Margin::symmetric(4, 0))
                .align(Align2::LEFT_CENTER);
            ui.put(inner, edit);
            return;
        }
        // Path segments, right-aligned when they do not fit so that the last ones stay visible.
        let segs = names::segments(&self.loc, &self.known, &self.drives);
        let font = theme::ui(500, 12.5);
        let widths: Vec<f32> =
            segs.iter().map(|(s, _)| theme::text_width(&pt, s, font.clone(), 0.0) + 12.0).collect();
        let sep_w = 12.0;
        let mut first = 0;
        while first + 1 < segs.len()
            && widths[first..].iter().sum::<f32>() + sep_w * (segs.len() - first) as f32 > inner.width()
        {
            first += 1;
        }
        let mut x = inner.left();
        let clip = pt.with_clip_rect(inner);
        let mut go = None;
        for (i, ((label, to), w)) in segs.iter().zip(&widths).enumerate().skip(first) {
            let last = i + 1 == segs.len();
            let sr = Rect::from_min_size(pos2(x, r.center().y - 10.0), vec2(*w, 20.0));
            let resp = ui.interact(sr.intersect(inner), id("seg").with(i), Sense::click());
            labelled(&resp, label, true);
            if last {
                clip.rect_filled(sr, 5.0, t.bg3);
            } else if resp.hovered() {
                clip.rect_filled(sr, 5.0, Color32::from_white_alpha(10));
            }
            theme::text(
                &clip,
                sr.center(),
                Align2::CENTER_CENTER,
                label,
                font.clone(),
                if last { t.hi } else { t.mid },
            );
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                go = Some(to.clone());
            }
            x = sr.right();
            if !last {
                theme::text(
                    &clip,
                    pos2(x + sep_w / 2.0, r.center().y),
                    Align2::CENTER_CENTER,
                    "\u{203a}",
                    font.clone(),
                    t.disabled,
                );
                x += sep_w;
            }
        }
        if let Some(to) = go {
            self.navigate(to);
        } else if bg.clicked() {
            self.edit_address();
        }
    }

    fn search_box(&mut self, ui: &mut Ui, r: Rect) {
        let t = p();
        let pt = ui.painter();
        pt.rect_filled(r, 7.0, t.inset);
        let ring = if self.focus == Focus::Search { t.accent } else { t.line };
        pt.rect_stroke(r, 7.0, Stroke::new(1.0, ring), StrokeKind::Inside);
        let ir = Rect::from_min_size(pos2(r.left() + 10.0, r.center().y - 7.0), Vec2::splat(14.0));
        icon::paint(pt, "search", ir, t.lo, 1.6);
        let inner = Rect::from_min_max(pos2(ir.right() + 3.0, r.top()), pos2(r.right() - 6.0, r.bottom()));
        let hint = format!("Search {}", self.loc.name());
        let edit = TextEdit::singleline(&mut self.search)
            .id(id("search"))
            .frame(Frame::NONE)
            .font(theme::ui(400, 12.5))
            .text_color(t.hi)
            .hint_text(theme::rt(hint, theme::ui(400, 12.5), t.lo))
            .margin(Margin::symmetric(4, 0))
            .align(Align2::LEFT_CENTER);
        ui.put(inner, edit);
    }

    /// Grips on the bottom-right corner and the right and bottom edges resize the window. It
    /// stays centred, so it grows by twice the drag.
    fn resize_grips(&mut self, ui: &mut Ui, r: Rect) {
        let grips = [
            (
                Rect::from_min_max(pos2(r.right() - 14.0, r.bottom() - 14.0), r.max),
                vec2(2.0, 2.0),
                CursorIcon::ResizeNwSe,
            ),
            (
                Rect::from_min_max(pos2(r.right() - 5.0, r.top() + 12.0), pos2(r.right(), r.bottom() - 14.0)),
                vec2(2.0, 0.0),
                CursorIcon::ResizeHorizontal,
            ),
            (
                Rect::from_min_max(
                    pos2(r.left() + 12.0, r.bottom() - 5.0),
                    pos2(r.right() - 14.0, r.bottom()),
                ),
                vec2(0.0, 2.0),
                CursorIcon::ResizeVertical,
            ),
        ];
        for (i, (g, k, cursor)) in grips.into_iter().enumerate() {
            let resp = ui.interact(g, id("grip").with(i), Sense::drag()).on_hover_cursor(cursor);
            if resp.dragged() {
                let d = resp.drag_delta() * k;
                self.size = [(self.size[0] + d.x).max(MIN_SIZE[0]), (self.size[1] + d.y).max(MIN_SIZE[1])];
            }
        }
        // The corner's three dots.
        let pt = ui.painter();
        for (dx, dy) in [(4.0, 4.0), (8.0, 4.0), (4.0, 8.0)] {
            pt.circle_filled(pos2(r.right() - dx - 2.0, r.bottom() - dy - 2.0), 0.9, p().lo);
        }
    }
}

/// Number of characters of `name` before its extension, the part a Save field selects.
fn stem_chars(name: &str) -> usize {
    match name.rfind('.') {
        Some(i) if i > 0 => name[..i].chars().count(),
        _ => name.chars().count(),
    }
}
