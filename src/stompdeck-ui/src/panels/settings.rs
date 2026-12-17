// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — settings sheet
// Copyright (C) 2026 Micca Dev
//
// The Settings sheet that covers the right side of the main window. It holds the unit's USB audio
// settings, which are read from and written to the unit, and the app's own settings.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! The Device section shows the unit's two USB audio settings, greyed with their last known values
//! while no unit is connected. The App section ends with the update check rows from `updates`.
//! Row geometry is a pure function, [`row_layout`], so tests can check it.

use std::sync::Arc;

use eframe::egui::{
    self, Align, Align2, Area, Color32, Context, FontId, Frame, Galley, Id, Layout, Margin, Order, Pos2,
    Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2,
};
use eframe::epaint::text::{LayoutJob, TextFormat};

use crate::app::EditorApp;
use crate::globals::GlobalId;
use crate::theme::{self, hex, p};
use crate::widgets::controls;
use crate::widgets::global_slider::{Look, Mode, global_slider, value_text};
use crate::widgets::tooltip::{Tip, TipExt};

/// Width of the sheet.
pub const SHEET_W: f32 = 560.0;
const PAD: f32 = 20.0;
/// Width of the USB audio sliders.
const SLIDER_W: f32 = 180.0;
const VALUE_W: f32 = 62.0;
const PART_GAP: f32 = 12.0;
/// Gap between a row's text and its control. Rows are at least `ROW_MIN_H` tall, plus `ROW_PAD`
/// above and below.
const ROW_GAP: f32 = 16.0;
const ROW_MIN_H: f32 = 44.0;
const ROW_PAD: f32 = 8.0;
/// Height of the slider box, with the 4-point track 9 points below its top.
const SLIDER_H: f32 = 22.0;

/// Track colour of a toggle that is off.
const TOGGLE_OFF: &str = "#2A2E38";

/// Geometry of one settings row, with the text on the left and the control on the right, both
/// centred vertically.
#[derive(Debug, Clone, Copy, PartialEq)]
struct RowLayout {
    height: f32,
    /// Width of the text column, where the label and help wrap.
    text_w: f32,
    /// Text block top and the control box, relative to the row's top-left.
    text_top: f32,
    control: Rect,
}

/// Height of the label line plus the help text, which starts two points below it.
fn text_block_h(help_h: f32) -> f32 {
    17.0 + if help_h > 0.0 { 2.0 + help_h } else { 0.0 }
}

/// Lays out a row `width` wide around a control of `control_w` by `control_h`. `help_h` is the
/// height of the wrapped help text, or 0 for none.
fn row_layout(width: f32, control_w: f32, control_h: f32, help_h: f32) -> RowLayout {
    let text_h = text_block_h(help_h);
    let height = text_h.max(control_h).max(ROW_MIN_H) + 2.0 * ROW_PAD;
    let control =
        Rect::from_min_size(pos2(width - control_w, (height - control_h) / 2.0), vec2(control_w, control_h));
    RowLayout {
        height,
        text_w: (width - control_w - ROW_GAP).max(40.0),
        text_top: (height - text_h) / 2.0,
        control,
    }
}

/// Width of the USB record control, a slider and its value.
fn rec_control_w() -> f32 {
    SLIDER_W + PART_GAP + VALUE_W
}

/// Width of the USB play mix control, a slider between the USB and RP labels, then its value.
fn mix_control_w(usb_w: f32, rp_w: f32) -> f32 {
    usb_w + PART_GAP + SLIDER_W + PART_GAP + rp_w + PART_GAP + VALUE_W
}

/// Heading of the Device section, which says so when no unit is connected.
fn device_header(ready: bool) -> &'static str {
    if ready { "DEVICE \u{b7} USB AUDIO" } else { "DEVICE \u{b7} USB AUDIO \u{b7} NOT CONNECTED" }
}

/// Wraps text to `width` with a fixed line height.
pub(crate) fn wrapped(
    pt: &egui::Painter,
    sections: &[(&str, FontId, Color32)],
    width: f32,
    line_h: f32,
) -> Arc<Galley> {
    let mut job = LayoutJob {
        wrap: egui::text::TextWrapping { max_width: width, ..Default::default() },
        ..Default::default()
    };
    for (s, font, color) in sections {
        job.append(
            s,
            0.0,
            TextFormat {
                font_id: font.clone(),
                color: *color,
                line_height: Some(line_h),
                ..Default::default()
            },
        );
    }
    pt.layout_job(job)
}

/// Section heading in small capitals.
fn section(ui: &mut Ui, label: &str) {
    ui.add_space(18.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 10.5), Sense::hover());
    theme::text_sp(
        ui.painter(),
        r.left_top(),
        Align2::LEFT_TOP,
        label,
        theme::ui(700, 10.5),
        p().tertiary,
        0.14,
    );
    ui.add_space(4.0);
}

/// Draws one row with its label and help on the left and room for a control on the right.
/// Returns the control's box in screen space. `dim` fades the whole row.
fn row(ui: &mut Ui, label: &str, help: &str, control_w: f32, control_h: f32, line: bool, dim: bool) -> Rect {
    let sections: &[(&str, FontId, Color32)] =
        if help.is_empty() { &[] } else { &[(help, theme::ui(400, 12.0), p().mid)] };
    row_rich(ui, label, sections, control_w, control_h, line, dim).0
}

/// Like [`row`], but the help text can mix styles. Also returns where the help text was drawn,
/// so that links inside it can be placed.
pub(crate) fn row_rich(
    ui: &mut Ui,
    label: &str,
    help: &[(&str, FontId, Color32)],
    control_w: f32,
    control_h: f32,
    line: bool,
    dim: bool,
) -> (Rect, Option<(Pos2, Arc<Galley>)>) {
    let t = p();
    let width = ui.available_width();
    let help_g = (!help.is_empty()).then(|| {
        let probe = row_layout(width, control_w, control_h, 0.0);
        wrapped(ui.painter(), help, probe.text_w, 16.0)
    });
    let l = row_layout(width, control_w, control_h, help_g.as_ref().map_or(0.0, |g| g.size().y));
    let (r, _) = ui.allocate_exact_size(vec2(width, l.height), Sense::hover());
    let mut pt = ui.painter().clone();
    if dim {
        pt.multiply_opacity(0.4);
    }
    let top = r.top() + l.text_top;
    theme::css_text(
        &pt,
        r.left(),
        r.left() + l.text_w,
        top,
        theme::CssAlign::Left,
        label,
        theme::ui(600, 13.0),
        17.0,
        0.0,
        t.hi,
        None,
    );
    let help_at = help_g.map(|g| {
        let at = pos2(r.left(), top + 19.0);
        pt.galley(at, g.clone(), t.mid);
        (at, g)
    });
    if line {
        ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, t.line_row));
    }
    (l.control.translate(r.min.to_vec2()), help_at)
}

/// A toggle switch filling `rect`, in the accent colour when on.
fn toggle(ui: &mut Ui, rect: Rect, id: Id, on: bool) -> egui::Response {
    let resp = ui.interact(rect, id, Sense::click());
    let k = ui.ctx().animate_bool_with_time(id.with("anim"), on, 0.12);
    let pt = ui.painter();
    pt.rect_filled(rect, 11.0, theme::mix(hex(TOGGLE_OFF), p().accent, k));
    pt.circle_filled(pos2(rect.left() + 3.0 + 8.0 + 18.0 * k, rect.center().y), 8.0, p().hi);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

impl EditorApp {
    /// Draws the Settings sheet over the main window. Esc or the close button closes it.
    pub fn settings_sheet(&mut self, ctx: &Context) {
        let t = p();
        let screen = ctx.content_rect();
        // Below the title bar and the toolbar, above the console.
        let bars = crate::app::TITLEBAR_H + crate::app::TOOLBAR_H;
        let top = screen.top() + bars;
        let h = screen.height() - bars - self.console_h();
        let rect = Rect::from_min_size(pos2(screen.right() - SHEET_W, top), vec2(SHEET_W, h));
        Area::new(Id::unique("settings")).order(Order::Foreground).fixed_pos(rect.min).show(ctx, |ui| {
            // No right margin here. The scroll area reaches into the right padding, so its
            // floating bar lies beside the rows and not over the controls on their right edge.
            let right = Margin { right: PAD as i8, ..Margin::ZERO };
            let frame = Frame::new()
                .fill(t.bg1)
                .stroke(Stroke::new(1.0, t.line))
                .inner_margin(Margin { right: 0, ..Margin::same(PAD as i8) })
                .shadow(egui::Shadow {
                    offset: [-20, 0],
                    blur: 40,
                    spread: 0,
                    color: Color32::from_black_alpha(128),
                });
            frame.show(ui, |ui| {
                ui.set_width(SHEET_W - PAD);
                ui.set_height(h - 2.0 * PAD);
                Frame::NONE.inner_margin(right).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(theme::rt("Settings", theme::display(700, 18.0), t.hi));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if controls::icon_button(ui, "close", "Close", "Esc", controls::IconBtn::on())
                                .clicked()
                            {
                                self.settings_open = false;
                            }
                        });
                    })
                });
                if ui.input(|i| i.key_pressed(egui::Key::Escape))
                    && self.dialog.is_none()
                    && self.file_dialog.is_none()
                {
                    self.settings_open = false;
                }
                ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    Frame::NONE.inner_margin(right).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        self.settings_device(ui);
                        self.settings_app(ui);
                        ui.add_space(8.0);
                    });
                    if self.preview().settings_scroll_end {
                        // Tests and screenshots set this to show the App rows at the bottom.
                        ui.scroll_to_cursor_animation(
                            Some(egui::Align::Max),
                            egui::style::ScrollAnimation::none(),
                        );
                    }
                });
            });
        });
    }

    fn settings_device(&mut self, ui: &mut Ui) {
        section(ui, device_header(self.is_ready()));
        self.usb_row(ui, GlobalId::UsbRec);
        self.usb_row(ui, GlobalId::UsbMix);
        ui.add_space(8.0);
        usb_info_callout(ui);
    }

    /// Draws one USB audio row, either the record level or the play mix.
    fn usb_row(&mut self, ui: &mut Ui, id: GlobalId) {
        let t = p();
        let rec = id == GlobalId::UsbRec;
        let caps_font = theme::ui(700, 10.0);
        let (usb_w, rp_w) = (
            theme::text_width(ui.painter(), "USB", caps_font.clone(), 0.1),
            theme::text_width(ui.painter(), "RP", caps_font.clone(), 0.1),
        );
        let (label, help, cw) = if rec {
            (
                "USB record level",
                "Level sent from the unit to the computer, from \u{2212}12 to +24 dB. At 0 dB it is unchanged.",
                rec_control_w(),
            )
        } else {
            (
                "USB play mix",
                "Balance at the unit's outputs between playback from the computer and the unit's own sound. In the centre both are equal.",
                mix_control_w(usb_w, rp_w),
            )
        };
        let raw = self.globals.get(id).shown();
        let mode = self.global_mode(raw);
        let offline = !self.is_ready();
        let cr = row(ui, label, help, cw, SLIDER_H, true, offline);
        let mut pt = ui.painter().clone();
        if mode == Mode::Off {
            pt.multiply_opacity(0.4);
        }
        let mut x = cr.left();
        if !rec {
            controls::caps(&pt, pos2(x, cr.center().y), Align2::LEFT_CENTER, "USB", t.tertiary);
            x += usb_w + PART_GAP;
        }
        let sbox = Rect::from_min_size(pos2(x, cr.top()), vec2(SLIDER_W, SLIDER_H));
        let track = Rect::from_min_size(pos2(sbox.left(), sbox.top() + 9.0), vec2(SLIDER_W, 4.0));
        let look = Look {
            track_h: 4.0,
            thumb_d: 16.0,
            track: t.bg3,
            fill: if rec { t.accent } else { t.signal },
            origin: id.factory(),
            tick: true,
            ring: true,
        };
        let (resp, out) = global_slider(
            ui,
            Id::unique(("usb", id.path())),
            track,
            SLIDER_H,
            id,
            raw,
            mode,
            &look,
            Some(id.factory()),
        );
        if rec {
            // Tick labels under the slider.
            let f = theme::mono(500, 10.0);
            let ty = sbox.top() + 24.0;
            let zero = crate::widgets::global_slider::x_of(track, id, id.factory());
            theme::text(&pt, pos2(sbox.left(), ty), Align2::LEFT_TOP, "\u{2212}12", f.clone(), t.lo);
            theme::text(&pt, pos2(zero, ty), Align2::CENTER_TOP, "0", f.clone(), t.lo);
            theme::text(&pt, pos2(sbox.right(), ty), Align2::RIGHT_TOP, "+24", f, t.lo);
        } else {
            controls::caps(
                &pt,
                pos2(sbox.right() + PART_GAP, cr.center().y),
                Align2::LEFT_CENTER,
                "RP",
                t.tertiary,
            );
        }
        let value = value_text(id, raw);
        let vcol = if mode == Mode::Live { t.hi } else { t.mid };
        theme::text(
            &pt,
            pos2(cr.right(), cr.center().y),
            Align2::RIGHT_CENTER,
            &value,
            theme::mono(500, 13.0),
            vcol,
        );
        let tip = if rec {
            format!("USB record level \u{b7} {value} \u{b7} \u{2212}12 \u{2026} +24 dB")
        } else {
            format!("USB play mix \u{b7} {value}")
        };
        let _ = resp.tip(Tip::new(tip));
        self.apply_global(id, out);
    }

    fn settings_app(&mut self, ui: &mut Ui) {
        section(ui, "APP");
        let cr = row(
            ui,
            "Connect to the unit at start",
            "Look for the unit on USB when the app starts and connect by itself",
            40.0,
            22.0,
            true,
            false,
        );
        if toggle(ui, cr, Id::unique("connect_at_start"), self.connect_at_start).clicked() {
            self.connect_at_start = !self.connect_at_start;
        }
        let cr = row(
            ui,
            "UI scale",
            "Auto adapts to the monitor and window \u{b7} Ctrl + / Ctrl \u{2212} / Ctrl 0",
            140.0,
            24.0,
            true,
            false,
        );
        let mut pick: Option<Option<f32>> = None;
        control_ui(ui, cr, |ui| {
            let cur = ui.ctx().zoom_factor();
            let label = match self.ui_scale {
                None => format!("Auto ({:.0} %)", cur * 100.0),
                Some(s) => format!("{:.0} %", s * 100.0),
            };
            egui::ComboBox::from_id_salt("uiscale").selected_text(label).show_ui(ui, |ui| {
                if ui.selectable_label(self.ui_scale.is_none(), "Auto").clicked() {
                    pick = Some(None);
                }
                for z in crate::scale::STEPS {
                    let sel = self.ui_scale.is_some_and(|s| (s - z).abs() < 0.01);
                    if ui.selectable_label(sel, format!("{:.0} %", z * 100.0)).clicked() {
                        pick = Some(Some(z));
                    }
                }
            });
        });
        if let Some(z) = pick {
            self.set_ui_scale(z);
        }
        let cr = row(ui, "Reduce motion", "No cable flow, slides or fades", 24.0, 24.0, true, false);
        control_ui(ui, cr, |ui| {
            ui.checkbox(&mut self.reduce_motion, "");
        });
        let dir = self.default_folder().to_string_lossy().into_owned();
        let cr = row(ui, "Default folder for files", &dir, 80.0, 24.0, true, false);
        let mut change = false;
        control_ui(ui, cr, |ui| {
            change = ui.button("Change\u{2026}").clicked();
        });
        if change {
            self.open_file_dialog(crate::file_dialog::Purpose::DefaultFolder);
        }
        let log = crate::app::log_file_path();
        let cr = row(ui, "Log file", &log.to_string_lossy(), 100.0, 24.0, true, false);
        control_ui(ui, cr, |ui| {
            if ui.button("Open folder").clicked()
                && let Some(dir) = log.parent()
            {
                let _ = std::process::Command::new("explorer").arg(dir).spawn();
            }
        });
        self.settings_update_rows(ui);
    }
}

/// egui widgets placed right-aligned in a row's control box.
fn control_ui(ui: &mut Ui, rect: Rect, add: impl FnOnce(&mut Ui)) {
    let mut child =
        ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::right_to_left(Align::Center)));
    add(&mut child);
}

/// Note under the USB rows on how USB audio is routed.
fn usb_info_callout(ui: &mut Ui) {
    let t = p();
    let w = ui.available_width();
    let pt = ui.painter().clone();
    let g = wrapped(
        &pt,
        &[
            ("USB audio: 2 channels to the computer, 2 back.", theme::ui(600, 12.0), t.hi),
            (
                " The unit sends its processed output. Sound from the computer is mixed at the outputs \u{2014} it does not go through the effects. To process a recorded track, send it into the guitar INPUT through a re-amp box.",
                theme::ui(400, 12.0),
                t.mid,
            ),
        ],
        w - 24.0,
        17.0,
    );
    let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y + 20.0), Sense::hover());
    pt.rect_filled(r, 10.0, t.bg2);
    pt.rect_stroke(r, 10.0, Stroke::new(1.0, t.line_soft), StrokeKind::Inside);
    pt.galley(Pos2::new(r.left() + 12.0, r.top() + 10.0), g, t.mid);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_centres_its_text_and_control() {
        // With one line of help, a row is its 44-point minimum plus 8 points above and below.
        let l = row_layout(520.0, 80.0, 16.0, 16.0);
        assert_eq!(l.height, 60.0);
        assert_eq!(l.text_top, (60.0 - 35.0) / 2.0);
        assert_eq!(l.control.right(), 520.0);
        assert_eq!(l.control.center().y, l.height / 2.0);
        assert_eq!(l.text_w, 520.0 - 80.0 - 16.0);
    }

    #[test]
    fn usb_rows_wrap_their_help_text() {
        // The record control is 254 points wide. That leaves 250 for the text, so the help wraps
        // to two lines.
        assert_eq!(rec_control_w(), 254.0);
        let l = row_layout(520.0, rec_control_w(), SLIDER_H, 32.0);
        assert_eq!(l.text_w, 250.0);
        assert_eq!(l.height, 67.0, "two help lines: 17 + 2 + 32 + 16");
        assert_eq!(l.control.right(), 520.0, "value column ends at the sheet's content edge");
        // The mix control has a label on each side of the slider, then the value.
        let w = mix_control_w(24.0, 14.0);
        assert_eq!(w, 24.0 + 12.0 + 180.0 + 12.0 + 14.0 + 12.0 + 62.0);
        let l = row_layout(520.0, w, SLIDER_H, 64.0);
        assert_eq!(l.height, 99.0, "four help lines");
        assert!((l.control.center().y - l.height / 2.0).abs() < 1e-3);
    }

    #[test]
    fn device_section_header() {
        assert_eq!(device_header(true), "DEVICE \u{b7} USB AUDIO");
        assert_eq!(device_header(false), "DEVICE \u{b7} USB AUDIO \u{b7} NOT CONNECTED");
    }
}
