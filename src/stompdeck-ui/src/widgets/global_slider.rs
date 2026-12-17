// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — sliders for the unit's global settings
// Copyright (C) 2026 Micca Dev
//
// One slider for the settings that belong to the unit rather than to a preset, such as the master
// level in the title bar and the USB audio levels in Settings. It maps raw values onto the track,
// handles pointer, wheel and key input, and fades out when the value cannot be changed.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Dragging puts the value where the pointer is on the track. The wheel and the arrow keys step
//! by one, or by the setting's big step with Shift, and a double-click can reset the value.

use eframe::egui::{self, Color32, Id, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2, pos2, vec2};

use super::controls::{faded_painter, hand_cursor, thumb_shadow};
use crate::globals::{self, GlobalId};
use crate::theme::hex;

/// Whether a control for a device-wide setting takes input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Faded and ignoring input, while offline, while the unit is busy or while the value is
    /// unknown.
    Off,
    /// Editable.
    Live,
}

/// Mode of a control for a device-wide setting. It is off when not connected, while the unit is
/// busy and while the value is unknown, and live otherwise.
pub fn mode_for(ready: bool, busy: bool, known: bool) -> Mode {
    if !ready || busy || !known { Mode::Off } else { Mode::Live }
}

/// Text for a device-wide value. An unknown value shows an em dash, never two hyphens.
pub fn value_text(g: GlobalId, raw: Option<i64>) -> String {
    raw.map_or_else(|| "\u{2014}".to_owned(), |v| g.label(v))
}

/// How the slider looks, which differs between the title bar and Settings.
#[derive(Debug, Clone, Copy)]
pub struct Look {
    /// Track height.
    pub track_h: f32,
    /// Thumb diameter.
    pub thumb_d: f32,
    /// Track colour.
    pub track: Color32,
    /// Fill colour.
    pub fill: Color32,
    /// The fill runs from this raw value to the thumb. The range minimum fills from the left end.
    pub origin: i64,
    /// Draws a thin tick mark at the origin.
    pub tick: bool,
    /// Draws the Settings thumb, which has a ring in the fill colour. Without it the thumb has
    /// only a soft shadow, as in the title bar.
    pub ring: bool,
}

/// What the slider did this frame.
#[derive(Debug, Default)]
pub struct Out {
    /// The new raw value, set only when it changed.
    pub value: Option<i64>,
    /// Set when the pointer is released after a press or drag, so the final value goes out at once.
    pub released: bool,
}

/// Horizontal position of `raw` on `track`.
pub fn x_of(track: Rect, g: GlobalId, raw: i64) -> f32 {
    let (lo, hi) = g.range();
    track.left() + track.width() * (g.clamp(raw) - lo) as f32 / (hi - lo) as f32
}

/// Raw value at horizontal position `x` on `track`.
pub fn raw_at(track: Rect, g: GlobalId, x: f32) -> i64 {
    let (lo, hi) = g.range();
    let f = ((x - track.left()) / track.width()).clamp(0.0, 1.0);
    lo + (f * (hi - lo) as f32).round() as i64
}

/// Draws the slider and handles its input. `track` is the line, and its full width spans the
/// range. The hit area reaches half a thumb past each end and is `hit_h` tall. A `raw` of `None`
/// means the value is unknown, so no thumb or fill is drawn.
#[allow(clippy::too_many_arguments)] // Plain drawing parameters that callers pass inline.
pub fn global_slider(
    ui: &mut Ui,
    id: Id,
    track: Rect,
    hit_h: f32,
    g: GlobalId,
    raw: Option<i64>,
    mode: Mode,
    look: &Look,
    reset: Option<i64>,
) -> (Response, Out) {
    let hit = Rect::from_center_size(track.center(), vec2(track.width() + look.thumb_d, hit_h));
    let mode = if raw.is_none() { Mode::Off } else { mode };
    let sense = match mode {
        Mode::Live => Sense::click_and_drag(),
        Mode::Off => Sense::hover(),
    };
    let resp = ui.interact(hit, id, sense);
    let mut out = Out::default();
    let cur = raw.unwrap_or(look.origin);
    if mode == Mode::Live {
        let mut new = None;
        if resp.is_pointer_button_down_on() || resp.dragged() {
            if resp.drag_started() || resp.is_pointer_button_down_on() {
                resp.request_focus();
            }
            if let Some(p) = resp.interact_pointer_pos() {
                new = Some(raw_at(track, g, p.x));
            }
        }
        if resp.drag_stopped() || resp.clicked() {
            out.released = true;
        }
        if resp.double_clicked()
            && let Some(r) = reset
        {
            new = Some(r);
            out.released = true;
        }
        if resp.hovered() && !resp.dragged() {
            let (notch, shift) = ui.input(|i| {
                let n: f32 = i
                    .events
                    .iter()
                    .map(|e| match e {
                        egui::Event::MouseWheel { delta, .. } => {
                            (delta.y + delta.x).signum() * f32::from(u8::from(*delta != Vec2::ZERO))
                        }
                        _ => 0.0,
                    })
                    .sum();
                (n, i.modifiers.shift)
            });
            if notch != 0.0 {
                new = Some(globals::step(g, cur, notch > 0.0, shift));
            }
            // The wheel belongs to the slider, not to a scroll area around it.
            ui.ctx().input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
        }
        if resp.has_focus() {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    id,
                    egui::EventFilter {
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        ..Default::default()
                    },
                )
            });
            let (up, down, shift) = ui.input(|i| {
                (
                    i.key_pressed(egui::Key::ArrowRight) || i.key_pressed(egui::Key::ArrowUp),
                    i.key_pressed(egui::Key::ArrowLeft) || i.key_pressed(egui::Key::ArrowDown),
                    i.modifiers.shift,
                )
            });
            if up || down {
                new = Some(globals::step(g, cur, up, shift));
            }
        }
        out.value = new.filter(|v| Some(*v) != raw);
    }

    let shown = out.value.or(raw);
    let pt = faded_painter(ui, mode == Mode::Off);
    let r = look.track_h / 2.0;
    let line = Rect::from_center_size(track.center(), vec2(track.width(), look.track_h));
    pt.rect_filled(line, r, look.track);
    let ox = x_of(track, g, look.origin);
    let (fill, thumb, ring) = (look.fill, hex("#F3F4F8"), look.fill);
    if let Some(v) = shown {
        let x = x_of(track, g, v);
        if (x - ox).abs() > 0.0 {
            pt.rect_filled(Rect::from_x_y_ranges(ox.min(x)..=ox.max(x), line.y_range()), r, fill);
        }
    }
    if look.tick {
        pt.vline(ox, (track.center().y - 7.0)..=(track.center().y + 7.0), Stroke::new(1.0, hex("#6B7180")));
    }
    if let Some(v) = shown {
        let c = pos2(x_of(track, g, v), track.center().y);
        paint_thumb(&pt, c, look, thumb, ring);
        if resp.has_focus() {
            pt.circle_stroke(
                c,
                look.thumb_d / 2.0 + if look.ring { 6.0 } else { 4.0 },
                Stroke::new(2.0, hex("#FF6A2B")),
            );
        }
    }
    (hand_cursor(resp, mode != Mode::Off), out)
}

fn paint_thumb(pt: &egui::Painter, c: Pos2, look: &Look, thumb: Color32, ring: Color32) {
    let d = look.thumb_d;
    if look.ring {
        thumb_shadow(pt, c, d, 2.0, 128);
        pt.circle_filled(c, d / 2.0 + 3.0, ring);
    } else {
        thumb_shadow(pt, c, d, 1.0, 140);
    }
    pt.circle_filled(c, d / 2.0, thumb);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_and_value_text() {
        assert_eq!(mode_for(false, false, true), Mode::Off, "offline");
        assert_eq!(mode_for(true, true, true), Mode::Off, "unit busy");
        assert_eq!(mode_for(true, false, false), Mode::Off, "not read");
        assert_eq!(mode_for(true, false, true), Mode::Live, "connected: always live");
        assert_eq!(value_text(GlobalId::Master, None), "\u{2014}");
        assert_eq!(value_text(GlobalId::Master, Some(5)), "05");
        assert_eq!(value_text(GlobalId::UsbMix, Some(85)), "70 RP");
        for g in GlobalId::ALL {
            assert_ne!(value_text(g, None), "--");
        }
    }

    #[test]
    fn track_mapping() {
        let t = Rect::from_min_size(pos2(100.0, 0.0), vec2(180.0, 4.0));
        // On a 180-point track the 0 dB tick sits at 60 and the middle of the mix at 90.
        assert_eq!(x_of(t, GlobalId::UsbRec, 12), 160.0);
        assert_eq!(x_of(t, GlobalId::UsbMix, 50), 190.0);
        assert_eq!(raw_at(t, GlobalId::UsbRec, 160.0), 12);
        assert_eq!(raw_at(t, GlobalId::UsbMix, 0.0), 0);
        assert_eq!(raw_at(t, GlobalId::UsbMix, 999.0), 100);
        assert_eq!(raw_at(t, GlobalId::Master, 280.0), 99);
    }
}
