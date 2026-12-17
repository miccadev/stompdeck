// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — splash screen
// Copyright (C) 2026 Micca Dev
//
// The start-up card. Its footer follows the app as it looks for the unit, connects and reads the
// presets. It closes by itself once the main window can show the unit's current preset, or when
// the user chooses to continue offline.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! The timing is a pure state machine on an injected clock, driven by [`Splash::tick`]. The state
//! shown comes from [`EditorApp::splash_phase`].

use std::time::Duration;

use eframe::egui::{
    self, Align2, Color32, Context, CursorIcon, FontId, Frame, Id, Key, Mesh, Modal, Modifiers, OpenUrl,
    Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2,
};
use stompdeck_core::client::Handshake;

use crate::app::EditorApp;
use crate::panels::about::first_baseline;
use crate::theme::{self, p};
use stompdeck_look::brand::{self, app_name_job, paint_app_mark};

/// Card size.
const W: f32 = 760.0;
const H: f32 = 480.0;
/// Height of the footer with the status bar and buttons.
const FOOTER_H: f32 = 116.0;
/// Shown at least this long, so that it never flashes past.
pub const MIN_SHOWN: f64 = 1.2;
/// After this long without a unit, the splash offers Continue offline.
pub const NO_UNIT_AFTER: f64 = 5.0;
/// Fade-out length.
const FADE_S: f64 = 0.160;
/// Frame time of the bar animation, for 30 frames a second at most.
const BAR_FRAME_S: f64 = 1.0 / 30.0;
/// One sweep of the indeterminate bar.
const SWEEP_S: f64 = 1.6;
const SUBTITLE: &str = stompdeck_look::brand::TAGLINE;
/// Colours used only by the splash.
const STATUS_TEXT: Color32 = Color32::from_rgb(0xE6, 0xE9, 0xEE);
const TRACK: Color32 = Color32::from_rgb(0x26, 0x2A, 0x34);
const FOOTER_LINE: Color32 = Color32::from_rgb(0x1E, 0x21, 0x29);
const CARD_RING: Color32 = Color32::from_rgb(0x22, 0x25, 0x2E);
const BUTTON_RING: Color32 = Color32::from_rgb(0x3A, 0x3F, 0x4C);
const VERSION: Color32 = Color32::from_rgb(0x6B, 0x71, 0x80);

/// What the footer shows.
#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    /// Looking for the unit. `connecting` is set once it is found and the link is opening.
    Looking { connecting: bool },
    /// Connected, with the presets being checked or read.
    Reading { model: String, done: usize },
    /// No unit found after [`NO_UNIT_AFTER`]. The app keeps looking and offers Continue offline.
    NoUnit,
    /// The unit was found but cannot be used. Offers Retry and Continue offline.
    Error { title: String, help: String },
    /// Connecting at start is turned off in the settings, so there is no bar.
    Offline,
}

/// A button in the splash footer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplashButton {
    Retry,
    ContinueOffline,
}

impl Phase {
    /// Status line, help line and dot colour.
    pub fn texts(&self) -> (String, String, Color32) {
        let t = p();
        match self {
            Phase::Looking { connecting: false } => (
                "Looking for the RP360 on USB\u{2026}".into(),
                "Make sure the unit is connected by USB and switched on.".into(),
                t.signal,
            ),
            Phase::Looking { connecting: true } => (
                "Connecting to the unit\u{2026}".into(),
                "Make sure the unit is connected by USB and switched on.".into(),
                t.signal,
            ),
            Phase::Reading { model, done } => (
                format!("Connected \u{b7} {model} \u{b7} reading presets {done} / {}", crate::app::SLOTS),
                "The saved copy is shown first. Only changed presets are read.".into(),
                t.on,
            ),
            Phase::NoUnit => (
                "No RP360 found yet".into(),
                "Connect it by USB and switch it on \u{2014} the app keeps looking.".into(),
                t.warn_running,
            ),
            Phase::Error { title, help } => (title.clone(), help.clone(), t.danger),
            Phase::Offline => (
                "Starting offline".into(),
                "Connecting at start is off (Settings \u{2192} App). Connect from the title bar.".into(),
                t.tertiary,
            ),
        }
    }

    /// Footer buttons, left to right.
    pub fn buttons(&self) -> &'static [SplashButton] {
        match self {
            Phase::NoUnit => &[SplashButton::ContinueOffline],
            Phase::Error { .. } => &[SplashButton::Retry, SplashButton::ContinueOffline],
            _ => &[],
        }
    }

    /// Whether the bar sweeps because there is no progress to show.
    fn animated(&self) -> bool {
        matches!(self, Phase::Looking { .. } | Phase::NoUnit)
    }
}

impl SplashButton {
    fn label(self) -> &'static str {
        match self {
            SplashButton::Retry => "Retry",
            SplashButton::ContinueOffline => "Continue offline",
        }
    }
}

/// Splash timing, in seconds on one clock. The app passes its real-time clock and tests pass
/// their own.
#[derive(Debug, Clone, Default)]
pub struct Splash {
    /// First frame it was shown.
    shown_at: Option<f64>,
    /// Fade start and length once closing.
    closing: Option<(f64, f64)>,
    /// A frozen state for screenshots. Such a splash never closes by itself.
    pub preview: Option<Phase>,
}

impl Splash {
    /// A splash that starts timing at its first tick.
    pub fn new() -> Self {
        Self::default()
    }

    /// A frozen splash in `phase`, for tests and the screenshot mode.
    #[cfg(any(test, feature = "dev-tools"))]
    pub fn preview(phase: Phase) -> Self {
        Self { preview: Some(phase), ..Self::default() }
    }

    /// Seconds shown so far.
    pub fn shown_for(&self, now: f64) -> f64 {
        self.shown_at.map_or(0.0, |at| now - at)
    }

    /// Advances to `now`. `can_close` says the main window can show what the splash waited for.
    /// The splash then closes once it has been shown for [`MIN_SHOWN`].
    pub fn tick(&mut self, now: f64, can_close: bool, reduce_motion: bool) {
        let at = *self.shown_at.get_or_insert(now);
        if can_close && self.preview.is_none() && now - at >= MIN_SHOWN {
            self.close(now, reduce_motion);
        }
    }

    /// Starts closing. The splash fades out, or goes at once with Reduce motion.
    pub fn close(&mut self, now: f64, reduce_motion: bool) {
        if self.closing.is_none() {
            self.closing = Some((now, if reduce_motion { 0.0 } else { FADE_S }));
        }
    }

    /// The fade-out has started.
    pub fn is_closing(&self) -> bool {
        self.closing.is_some()
    }

    /// Whether the fade has finished. The app then drops the splash and stops repainting for it.
    pub fn done(&self, now: f64) -> bool {
        self.closing.is_some_and(|(at, len)| now - at >= len)
    }

    /// Opacity of the card and backdrop, which stays at 1 until the fade starts.
    pub fn opacity(&self, now: f64) -> f32 {
        match self.closing {
            None => 1.0,
            Some((_, len)) if len <= 0.0 => 0.0,
            Some((at, len)) => (1.0 - (now - at) / len).clamp(0.0, 1.0) as f32,
        }
    }

    /// When the next frame is needed. The fade runs at display rate and the moving bar at 30
    /// frames a second, or not at all with Reduce motion. The minimum display time and the switch
    /// to the no-unit state get a timed frame. Progress and state changes repaint through the
    /// device link.
    pub fn next_repaint(&self, now: f64, phase: &Phase, can_close: bool, reduce_motion: bool) -> Option<f64> {
        if let Some((at, len)) = self.closing {
            return (now - at < len).then_some(1.0 / 60.0);
        }
        let shown = self.shown_for(now);
        let mut next: Option<f64> = None;
        let mut at = |dt: f64| next = Some(next.map_or(dt, |n: f64| n.min(dt)).max(0.005));
        if phase.animated() && !reduce_motion && self.preview.is_none() {
            at(BAR_FRAME_S);
        }
        if can_close && self.preview.is_none() && shown < MIN_SHOWN {
            at(MIN_SHOWN - shown);
        }
        if matches!(phase, Phase::Looking { connecting: false }) && shown < NO_UNIT_AFTER {
            at(NO_UNIT_AFTER - shown);
        }
        next
    }
}

/// Id of the card, which the layout test reads back.
pub fn card_id() -> Id {
    Id::unique("splash_card")
}

impl EditorApp {
    /// The state the splash shows.
    pub fn splash_phase(&self) -> Phase {
        let Some(s) = &self.splash else { return Phase::Looking { connecting: false } };
        if let Some(phase) = &s.preview {
            return phase.clone();
        }
        if !self.connect_at_start && self.client.is_none() {
            return Phase::Offline;
        }
        if let Some((title, help)) = self.link_error.clone() {
            return Phase::Error { title, help };
        }
        if self.not_ready.is_some() {
            return Phase::Error {
                title: "The unit is not ready".into(),
                help: "Switch the unit off and on again, then Retry.".into(),
            };
        }
        match self.handshake() {
            Some(Handshake::Ready) => Phase::Reading {
                model: self.unit_model().unwrap_or_else(|| "RP360".into()),
                done: self.user_known_count(),
            },
            Some(Handshake::Failed(_)) => Phase::Error {
                title: "The unit is not ready".into(),
                help: "Switch the unit off and on again, then Retry.".into(),
            },
            Some(Handshake::Disconnected) | None => {
                if s.shown_for(self.now()) >= NO_UNIT_AFTER {
                    Phase::NoUnit
                } else {
                    Phase::Looking { connecting: false }
                }
            }
            Some(_) => Phase::Looking { connecting: true },
        }
    }

    /// The splash may close once the whole user bank is in the library and the unit's current
    /// preset is on screen, so that nothing loads in visibly after it. Without a connection at
    /// start it waits only for the saved user bank, or for finding that there is none.
    pub fn splash_can_close(&self, phase: &Phase) -> bool {
        match phase {
            Phase::Offline => self.saved_bank_loaded(),
            _ => self.is_ready() && self.edit_buffer_shown && self.user_known_count() == crate::app::SLOTS,
        }
    }

    /// Acts on a footer button. Enter and Esc also count as Continue offline.
    pub fn splash_button(&mut self, b: SplashButton) {
        let now = self.now();
        let reduce = self.reduce_motion;
        match b {
            SplashButton::Retry => self.retry_connect(),
            SplashButton::ContinueOffline => {
                self.log(
                    crate::app::Dir::Info,
                    "splash: continued offline, the app keeps looking for the unit",
                );
                self.continue_offline();
                if let Some(s) = self.splash.as_mut() {
                    s.close(now, reduce);
                }
            }
        }
    }

    /// Enter and Esc mean Continue offline while that button is shown. Otherwise the splash takes
    /// no keys, as it closes by itself.
    pub fn splash_keys(&mut self, ctx: &Context) {
        let Some(s) = self.splash.as_ref() else { return };
        if s.is_closing() || !self.splash_phase().buttons().contains(&SplashButton::ContinueOffline) {
            return;
        }
        let hit = ctx.input_mut(|i| {
            i.consume_key(Modifiers::NONE, Key::Escape) | i.consume_key(Modifiers::NONE, Key::Enter)
        });
        if hit {
            self.splash_button(SplashButton::ContinueOffline);
        }
    }

    /// Draws the splash on top of everything and schedules its own repaints.
    pub fn splash_overlay(&mut self, ctx: &Context) {
        let now = self.now();
        let reduce = self.reduce_motion;
        if self.splash.is_none() {
            return;
        }
        let phase = self.splash_phase();
        let can_close = self.splash_can_close(&phase);
        let Some(s) = self.splash.as_mut() else { return };
        s.tick(now, can_close, reduce);
        if s.done(now) {
            self.splash = None;
            return;
        }
        let alpha = s.opacity(now);
        let anim = if reduce || s.preview.is_some() { None } else { Some(s.shown_for(now)) };
        let t = p();
        let backdrop =
            Color32::from_rgba_unmultiplied(t.bg0.r(), t.bg0.g(), t.bg0.b(), (153.0 * alpha).round() as u8);
        let mut pressed = None;
        Modal::new(Id::unique("splash")).backdrop_color(backdrop).frame(Frame::NONE).show(ctx, |ui| {
            ui.multiply_opacity(alpha);
            let (rect, _) = ui.allocate_exact_size(vec2(W, H), Sense::hover());
            ui.interact(rect, card_id(), Sense::hover());
            pressed = card(ui, rect, &phase, anim);
        });
        if let Some(b) = pressed {
            self.splash_button(b);
        }
        let Some(s) = self.splash.as_ref() else { return };
        if let Some(dt) = s.next_repaint(now, &phase, can_close, reduce) {
            ctx.request_repaint_after(Duration::from_secs_f64(dt));
        }
    }
}

/// Draws the card and returns the footer button clicked. `anim` is the time for the moving bar,
/// or `None` to keep it still for Reduce motion or a screenshot.
fn card(ui: &mut Ui, r: Rect, phase: &Phase, anim: Option<f64>) -> Option<SplashButton> {
    let t = p();
    let pt = ui.painter().with_clip_rect(r);
    brand::ember_background(&pt, r, 14.0, brand::Ember { centre_y: 1.0, rx: 0.8, ry: 0.7 });
    // Stretch the waves over a band between the text and the footer.
    let at = |x: f32, y: f32| r.min + vec2(x * W / 600.0, 236.0 + (y - 190.0) * 150.0 / 180.0);
    brand::waves(&pt, at, brand::WaveStyle { halo: 0.12, cyan: 0.9, orange: 0.7 });

    // App mark and name, subtitle, chips and copyright, top left.
    let x = r.left() + 56.0;
    let top = r.top() + 52.0;
    paint_app_mark(&pt, Rect::from_min_size(pos2(x, top), vec2(56.0, 56.0)));
    let g = pt.layout_job(app_name_job(44.0, -0.88));
    pt.galley(pos2(x + 56.0 + 16.0, top + (56.0 - g.size().y) / 2.0), g, t.hi);
    // Inter's normal line height at 14 points is about 17.
    let sub_top = top + 56.0 + 18.0;
    theme::css_text(
        &pt,
        x,
        r.right(),
        sub_top,
        theme::CssAlign::Left,
        SUBTITLE,
        theme::ui(400, 14.0),
        17.0,
        0.0,
        t.mid,
        None,
    );
    // The chip row: OPEN SOURCE and the licence.
    let chips_top = sub_top + 17.0 + 20.0;
    let cx = chip(
        &pt,
        x,
        chips_top,
        "OPEN SOURCE",
        theme::ui(700, 10.0),
        0.12,
        t.signal,
        t.signal.gamma_multiply(0.1),
        t.signal_dim,
    ) + 8.0;
    chip(&pt, cx, chips_top, "GPL-3.0-or-later", theme::mono(500, 11.0), 0.0, t.console_text, t.bg2, t.line);
    // Copyright line with a link to the author's page.
    let copyright_top = chips_top + 22.0 + 10.0;
    let lead = format!("\u{a9} 2026 {} \u{b7} ", crate::AUTHOR);
    let lr = theme::css_text(
        &pt,
        x,
        r.right(),
        copyright_top,
        theme::CssAlign::Left,
        &lead,
        theme::ui(400, 12.5),
        12.5,
        0.0,
        t.mid,
        None,
    );
    let label = crate::AUTHOR_URL.trim_start_matches("https://");
    let g = pt.layout_no_wrap(label.to_owned(), theme::ui(400, 12.5), t.signal);
    let base = first_baseline(&g, g.size().y * 0.8);
    let link = Rect::from_min_size(pos2(lr.right(), lr.top()), g.size());
    pt.galley(link.min, g, t.signal);
    pt.hline(link.x_range(), link.top() + base + 3.0, Stroke::new(1.0, t.signal));
    let resp = ui.interact(link, Id::unique("splash_link"), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, label));
    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        // Opens the browser and keeps the splash.
        ui.ctx().open_url(OpenUrl::new_tab(crate::AUTHOR_URL));
    }
    // Version, top right.
    let version = format!("v{}", env!("CARGO_PKG_VERSION"));
    theme::text(
        &pt,
        pos2(r.right() - 22.0, r.top() + 22.0),
        Align2::RIGHT_TOP,
        version,
        theme::mono(500, 11.0),
        VERSION,
    );

    let pressed = footer(ui, &pt, r, phase, anim);
    pt.rect_stroke(r, 14.0, Stroke::new(1.0, CARD_RING), StrokeKind::Inside);
    pressed
}

/// Draws the footer with the progress bar, the status and help lines and the buttons.
fn footer(
    ui: &mut Ui,
    pt: &egui::Painter,
    r: Rect,
    phase: &Phase,
    anim: Option<f64>,
) -> Option<SplashButton> {
    let t = p();
    let f = Rect::from_min_max(pos2(r.left(), r.bottom() - FOOTER_H), r.max);
    pt.rect_filled(
        f,
        egui::CornerRadius { nw: 0, ne: 0, sw: 14, se: 14 },
        Color32::from_rgba_unmultiplied(10, 11, 15, 230),
    );
    pt.hline(f.x_range(), f.top() + 0.5, Stroke::new(1.0, FOOTER_LINE));
    let (x0, x1) = (f.left() + 56.0, f.right() - 56.0);
    let bar = Rect::from_min_max(pos2(x0, f.top() + 24.0), pos2(x1, f.top() + 28.0));
    match phase {
        Phase::Offline => {}
        Phase::Error { .. } => {
            pt.rect_filled(bar, 2.0, TRACK);
        }
        Phase::Reading { done, .. } => {
            pt.rect_filled(bar, 2.0, TRACK);
            let w = bar.width() * (*done as f32 / crate::app::SLOTS as f32).clamp(0.0, 1.0);
            if w > 0.5 {
                let fill = Rect::from_min_size(bar.min, vec2(w, bar.height()));
                pt.rect_filled(fill.expand(1.5), 3.5, t.accent.gamma_multiply(0.25));
                gradient(pt, fill, &[(0.0, t.accent), (1.0, t.accent_light)]);
            }
        }
        Phase::Looking { .. } | Phase::NoUnit => {
            pt.rect_filled(bar, 2.0, TRACK);
            // A glint sweeps along the bar. With Reduce motion it stays still.
            let seg = 0.28;
            let left = anim.map_or(0.22, |s| ((s / SWEEP_S).fract() * (1.0 + seg) - seg) as f32);
            let a = bar.left() + bar.width() * left;
            let glint =
                Rect::from_min_max(pos2(a, bar.top()), pos2(a + bar.width() * seg as f32, bar.bottom()));
            let clear = Color32::from_rgba_unmultiplied(t.signal.r(), t.signal.g(), t.signal.b(), 0);
            gradient(&pt.with_clip_rect(bar), glint, &[(0.0, clear), (0.5, t.signal), (1.0, clear)]);
        }
    }
    let (status, help, dot) = phase.texts();
    // Status and help lines, centred on the buttons.
    let row_top = bar.bottom() + 18.0;
    let row_c = row_top + 18.3;
    let dc = pos2(x0 + 4.0, row_c);
    pt.circle_filled(dc, 7.0, dot.gamma_multiply(0.12));
    pt.circle_filled(dc, 5.5, dot.gamma_multiply(0.25));
    pt.circle_filled(dc, 4.0, dot);
    let tx = x0 + 8.0 + 14.0;
    let buttons = phase.buttons();
    let font = theme::ui(600, 13.0);
    let widths: Vec<f32> =
        buttons.iter().map(|b| theme::text_width(pt, b.label(), font.clone(), 0.0) + 32.0).collect();
    let bw: f32 = widths.iter().sum::<f32>() + 8.0 * widths.len().saturating_sub(1) as f32;
    let text_right = if buttons.is_empty() { x1 } else { x1 - bw - 16.0 };
    let st = theme::ellipsize(pt, &status, theme::mono(500, 12.5), text_right - tx);
    theme::text(pt, pos2(tx, row_c - 3.0), Align2::LEFT_BOTTOM, st, theme::mono(500, 12.5), STATUS_TEXT);
    let hl = theme::ellipsize(pt, &help, theme::ui(400, 12.0), text_right - tx);
    theme::text(pt, pos2(tx, row_c + 3.0), Align2::LEFT_TOP, hl, theme::ui(400, 12.0), t.tertiary);
    let mut pressed = None;
    let mut bx = x1 - bw;
    for (b, w) in buttons.iter().zip(widths) {
        let br = Rect::from_min_size(pos2(bx, row_c - 16.0), vec2(w, 32.0));
        let resp = ui.interact(br, Id::unique(("splash_btn", b.label())), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, b.label()));
        let fill = if resp.hovered() { t.bg3 } else { Color32::from_white_alpha(10) };
        pt.rect(br, 8.0, fill, Stroke::new(1.0, BUTTON_RING), StrokeKind::Inside);
        theme::text(pt, br.center(), Align2::CENTER_CENTER, b.label(), font.clone(), STATUS_TEXT);
        if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            pressed = Some(*b);
        }
        bx += w + 8.0;
    }
    pressed
}

/// Fills `r` with a horizontal gradient. Each stop is a position from 0 to 1 and a colour.
fn gradient(pt: &egui::Painter, r: Rect, stops: &[(f32, Color32)]) {
    let mut mesh = Mesh::default();
    for (i, &(at, c)) in stops.iter().enumerate() {
        let x = r.left() + r.width() * at;
        mesh.colored_vertex(pos2(x, r.top()), c);
        mesh.colored_vertex(pos2(x, r.bottom()), c);
        if i > 0 {
            let k = (i * 2) as u32;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k - 1, k + 1, k);
        }
    }
    pt.add(Shape::mesh(mesh));
}

/// Draws a chip at `x` and returns its right edge.
// The two chips differ in every style argument, so a style struct would only rename them.
#[allow(clippy::too_many_arguments)]
fn chip(
    pt: &egui::Painter,
    x: f32,
    top: f32,
    s: &str,
    font: FontId,
    ls_em: f32,
    color: Color32,
    fill: Color32,
    ring: Color32,
) -> f32 {
    let w = theme::text_width(pt, s, font.clone(), ls_em) + ls_em * font.size + 16.0;
    let r = Rect::from_min_size(pos2(x, top), vec2(w, 22.0));
    pt.rect(r, 6.0, fill, Stroke::new(1.0, ring), StrokeKind::Inside);
    theme::css_text(
        pt,
        r.left() + 8.0,
        r.right(),
        top,
        theme::CssAlign::Left,
        s,
        font,
        22.0,
        ls_em,
        color,
        None,
    );
    r.right()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// It closes once the preset can be shown, never before 1.2 s, with a 160 ms fade.
    #[test]
    fn closes_when_the_preset_is_shown_after_at_least_1_2_s() {
        let mut s = Splash::new();
        s.tick(10.0, false, false);
        s.tick(10.5, true, false);
        assert!(!s.is_closing(), "shown 0.5 s only");
        s.tick(11.0, true, false);
        assert!(!s.is_closing());
        s.tick(11.25, true, false);
        assert!(s.is_closing(), "1.2 s and the preset is there");
        assert!(!s.done(11.35) && s.done(11.25 + FADE_S + 1e-9), "160 ms fade-out");
        assert!(s.opacity(11.33) > 0.4 && s.opacity(11.33) < 0.6);
        // While it waits for the unit, it never closes by itself.
        let mut s = Splash::new();
        s.tick(0.0, false, false);
        s.tick(600.0, false, false);
        assert!(!s.is_closing());
    }

    /// With Reduce motion, Continue offline closes at once without a fade. A screenshot preview
    /// never closes.
    #[test]
    fn close_is_immediate_with_reduce_motion_and_previews_stay() {
        let mut s = Splash::new();
        s.tick(5.0, false, true);
        s.close(5.5, true);
        assert!(s.done(5.5));
        assert_eq!(s.next_repaint(5.5, &Phase::NoUnit, false, true), None, "no repaints after close");
        let mut s = Splash::preview(Phase::NoUnit);
        s.tick(0.0, true, false);
        s.tick(100.0, true, false);
        assert!(!s.is_closing());
    }

    /// The moving bar repaints at 30 frames a second. With Reduce motion only the timed steps
    /// repaint, and nothing does while reading because the link repaints.
    #[test]
    fn repaint_schedule() {
        let mut s = Splash::new();
        s.tick(0.0, false, false);
        let looking = Phase::Looking { connecting: false };
        assert_eq!(s.next_repaint(0.0, &looking, false, false), Some(BAR_FRAME_S));
        assert_eq!(s.next_repaint(1.0, &looking, false, true), Some(NO_UNIT_AFTER - 1.0));
        let reading = Phase::Reading { model: "RP360 XP".into(), done: 3 };
        assert_eq!(s.next_repaint(0.5, &reading, false, true), None);
        let wait = s.next_repaint(0.5, &reading, true, true).expect("minimum");
        assert!((wait - 0.7).abs() < 1e-9);
        assert_eq!(s.next_repaint(6.0, &Phase::NoUnit, false, true), None);
    }

    /// Texts, buttons and colours of the four states.
    #[test]
    fn states_texts_and_buttons() {
        let t = p();
        let (st, help, dot) = Phase::Looking { connecting: false }.texts();
        assert_eq!(
            (st.as_str(), help.as_str(), dot),
            (
                "Looking for the RP360 on USB\u{2026}",
                "Make sure the unit is connected by USB and switched on.",
                t.signal
            )
        );
        let (st, help, dot) = Phase::Reading { model: "RP360 XP".into(), done: 37 }.texts();
        assert_eq!(st, "Connected \u{b7} RP360 XP \u{b7} reading presets 37 / 99");
        assert_eq!(
            (help.as_str(), dot),
            ("The saved copy is shown first. Only changed presets are read.", t.on)
        );
        let (st, _, dot) = Phase::NoUnit.texts();
        assert_eq!((st.as_str(), dot), ("No RP360 found yet", p().warn_running));
        assert_eq!(Phase::NoUnit.buttons(), [SplashButton::ContinueOffline]);
        let err = Phase::Error { title: "The unit is in use by another program".into(), help: "x".into() };
        assert_eq!(err.texts().2, t.danger);
        assert_eq!(err.buttons(), [SplashButton::Retry, SplashButton::ContinueOffline]);
        assert!(Phase::Looking { connecting: true }.buttons().is_empty());
        for phase in [Phase::Looking { connecting: true }, Phase::NoUnit, err] {
            assert!(!phase.texts().0.contains("COM"), "no port names");
        }
    }
}
