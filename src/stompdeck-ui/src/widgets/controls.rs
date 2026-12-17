// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — small hand-painted controls
// Copyright (C) 2026 Micca Dev
//
// Buttons, pills, chips, LEDs, segmented controls, tabs, sliders, the ON switch, the stomp
// footswitch and the strip scrollbar. Each takes egui's interaction and paints its own look, and
// the panels use them in place of egui's stock widgets.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Sizes are in points. A disabled control senses only hover, for its tooltip, and never takes
//! clicks or drags.

use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontId, Id, Painter, Pos2, Rect, Response, Sense, Stroke, StrokeKind,
    Ui, Vec2, pos2, vec2,
};

use super::knob::{KnobEvent, RawRange, interact_value};
use super::tooltip::{Tip, TipExt};
use super::{colours, icon};
use crate::paint::{glow, radial_disc, shadow};
use crate::theme::{self, alpha, mix, p};

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

/// The painter of `ui`, at 40 percent opacity when `faded`, for disabled or unavailable controls.
pub(super) fn faded_painter(ui: &Ui, faded: bool) -> Painter {
    let mut painter = ui.painter().clone();
    if faded {
        painter.multiply_opacity(0.4);
    }
    painter
}

/// Fill of a solid button in `base`, a little darker while pressed and a little lighter on hover.
pub fn button_fill(base: Color32, hovered: bool, pressed: bool) -> Color32 {
    if pressed {
        mix(base, Color32::BLACK, 0.08)
    } else if hovered {
        mix(base, Color32::WHITE, 0.08)
    } else {
        base
    }
}

/// Keyboard focus ring of a button with corner radius `r`, an accent line two points outside it.
pub fn focus_ring(painter: &Painter, rect: Rect, r: f32) {
    painter.rect_stroke(rect.expand(2.0), r + 2.0, Stroke::new(2.0, p().accent), StrokeKind::Outside);
}

/// `resp` with the pointing-hand cursor on hover while `enabled`.
pub(super) fn hand_cursor(resp: Response, enabled: bool) -> Response {
    if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp }
}

/// Drop shadow of a circular slider thumb of diameter `d` at `c`, blurred and offset `dy` down, in
/// black with alpha `black_alpha`.
pub(super) fn thumb_shadow(painter: &Painter, c: Pos2, d: f32, dy: f32, black_alpha: u8) {
    let rect = Rect::from_center_size(c, Vec2::splat(d));
    shadow(painter, rect, d / 2.0, dy, 4.0, 0.0, Color32::from_black_alpha(black_alpha));
}

/// Line width of a button icon drawn `size` points wide. Icons have a 1.6 line on their 24-unit
/// grid, and buttons draw them a quarter heavier.
fn button_icon_stroke(size: f32) -> f32 {
    1.6 * size / 24.0 * 1.25
}

// ---------------------------------------------------------------------------
// Buttons
// ---------------------------------------------------------------------------

/// State of an icon button.
#[derive(Debug, Clone, Copy, Default)]
pub struct IconBtn {
    /// Shown pressed, for a toggle that is on.
    pub toggled: bool,
    /// Takes clicks. A disabled button is dimmed.
    pub enabled: bool,
}

impl IconBtn {
    /// An enabled button that is not toggled.
    pub fn on() -> Self {
        Self { enabled: true, ..Default::default() }
    }
}

/// The 32-point icon button of the title bar and toolbar.
pub fn icon_button(ui: &mut Ui, icon_name: &str, tooltip: &str, shortcut: &str, b: IconBtn) -> Response {
    icon_button_sized(ui, icon_name, tooltip, shortcut, b, 32.0, 18.0)
}

/// [`icon_button`] of any `size`, with an icon `icon_size` points wide.
pub fn icon_button_sized(
    ui: &mut Ui,
    icon_name: &str,
    tooltip: &str,
    shortcut: &str,
    b: IconBtn,
    size: f32,
    icon_size: f32,
) -> Response {
    let sense = if b.enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), sense);
    let t = p();
    let painter = ui.painter();
    let pressed = resp.is_pointer_button_down_on();
    let mut col = if !b.enabled { t.disabled } else { t.icon };
    if b.enabled && (resp.hovered() || b.toggled) {
        let fill = if b.toggled { t.accent_tint } else { t.bg3 };
        painter.rect_filled(rect, 6.0, fill);
        col = if b.toggled { t.accent } else { t.hi };
    }
    if pressed {
        col = t.accent;
    }
    let off = if pressed { vec2(0.0, 1.0) } else { Vec2::ZERO };
    icon::paint(
        painter,
        icon_name,
        Rect::from_center_size(rect.center() + off, Vec2::splat(icon_size)),
        col,
        button_icon_stroke(icon_size),
    );
    hand_cursor(resp.tip(Tip::new(tooltip).shortcut(shortcut)), b.enabled)
}

/// Look of a text button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtnKind {
    Primary,
    Danger,
    Ghost,
}

/// What sits before a button's label, in a 16-point slot.
#[derive(Clone, Copy)]
enum Lead<'a> {
    Icon(&'a str),
    /// A spinner at time `.0` in colour `.1`.
    Spinner(f64, Color32),
}

/// Text button of height `h`, with an optional icon before the label. Buttons taller than 32
/// points get rounder corners.
pub fn button(
    ui: &mut Ui,
    kind: BtnKind,
    icon_name: Option<&str>,
    label: &str,
    h: f32,
    enabled: bool,
) -> Response {
    text_button(ui, kind, icon_name.map(Lead::Icon), label, h, enabled)
}

/// [`button`] with a spinner where the icon would be, for an action that is under way. `time` turns
/// the spinner. The caller keeps the frames coming while it shows.
pub fn spinner_button(
    ui: &mut Ui,
    kind: BtnKind,
    label: &str,
    h: f32,
    time: f64,
    color: Color32,
) -> Response {
    text_button(ui, kind, Some(Lead::Spinner(time, color)), label, h, true)
}

fn text_button(
    ui: &mut Ui,
    kind: BtnKind,
    lead: Option<Lead>,
    label: &str,
    h: f32,
    enabled: bool,
) -> Response {
    let t = p();
    let font = match kind {
        BtnKind::Primary | BtnKind::Danger => theme::ui(700, 13.0),
        _ => theme::ui(600, 13.0),
    };
    let tw = theme::text_width(ui.painter(), label, font.clone(), 0.0);
    let iw = if lead.is_some() { 16.0 + 6.0 } else { 0.0 };
    let pad = if h >= 34.0 { 16.0 } else { 12.0 };
    let size = vec2(tw + iw + pad * 2.0, h);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    // Label the button for screen readers. Tests also find buttons by this text.
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    let painter = faded_painter(ui, !enabled);
    let r = if h > 32.0 { 8.0 } else { 6.0 };
    let hovered = enabled && resp.hovered();
    let pressed = enabled && resp.is_pointer_button_down_on();
    let (fill, text_col) = match kind {
        BtnKind::Primary => (t.accent, t.on_accent),
        BtnKind::Danger => (t.danger, t.on_danger),
        BtnKind::Ghost => (Color32::TRANSPARENT, t.icon),
    };
    let fill = match kind {
        BtnKind::Primary | BtnKind::Danger => button_fill(fill, hovered, pressed),
        _ => {
            if hovered {
                t.bg3
            } else {
                fill
            }
        }
    };
    painter.rect_filled(rect, r, fill);
    if kind == BtnKind::Ghost {
        painter.rect_stroke(rect, r, Stroke::new(1.0, t.line), StrokeKind::Inside);
    }
    if resp.has_focus() {
        focus_ring(&painter, rect, r);
    }
    let mut x = rect.left() + pad;
    let slot = pos2(x + 8.0, rect.center().y);
    match lead {
        Some(Lead::Icon(ic)) => icon::paint(
            &painter,
            ic,
            Rect::from_center_size(slot, Vec2::splat(16.0)),
            text_col,
            button_icon_stroke(16.0),
        ),
        Some(Lead::Spinner(time, color)) => spinner(&painter, slot, 6.0, color, time),
        None => {}
    }
    x += iw;
    theme::text(&painter, pos2(x, rect.center().y), Align2::LEFT_CENTER, label, font, text_col);
    hand_cursor(resp, enabled)
}

/// A spinning arc for waiting states such as connecting.
pub fn spinner(painter: &Painter, c: Pos2, r: f32, color: Color32, time: f64) {
    let a0 = (time * 360.0) as f32 % 360.0;
    crate::paint::arc(painter, c, r, a0, a0 + 270.0, 2.0, color);
}

// ---------------------------------------------------------------------------
// Pills, chips, LEDs
// ---------------------------------------------------------------------------

/// Colour family of a pill or chip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Signal,
    On,
    Warn,
    Danger,
}

impl Tone {
    /// Base, tinted fill, ring and text colours.
    pub fn colors(self) -> (Color32, Color32, Color32, Color32) {
        let t = p();
        match self {
            Tone::Neutral => (t.tertiary, t.bg2, t.line, t.mid),
            Tone::Signal => (t.signal, t.signal_tint, alpha(t.signal, 0.35), t.signal),
            Tone::On => (t.on, t.on_tint, t.on_ring, t.on_text),
            Tone::Warn => (t.warn, t.warn_tint, t.warn_ring, t.warn_text),
            Tone::Danger => (t.danger, t.danger_tint, t.danger_ring, t.danger_text),
        }
    }
}

/// A rounded pill with a tinted fill, a ring, text and an optional glowing dot or icon, laid out
/// in `ui`. `dot_alpha` lets callers pulse the dot.
pub fn pill(
    ui: &mut Ui,
    tone: Tone,
    text: &str,
    h: f32,
    dot: bool,
    dot_alpha: f32,
    icon_name: Option<&str>,
) -> Response {
    let font = theme::ui(600, if h >= 28.0 { 12.5 } else { 11.5 });
    let tw = theme::text_width(ui.painter(), text, font.clone(), 0.0);
    let pad = if h >= 28.0 { 12.0 } else { 8.0 };
    let lead = if icon_name.is_some() {
        14.0 + 6.0
    } else if dot {
        8.0 + 8.0
    } else {
        0.0
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(tw + lead + pad * 2.0, h), Sense::click());
    paint_pill(ui.painter(), rect, tone, text, font, dot, dot_alpha, icon_name);
    resp
}

/// Paints the pill of [`pill`] into `rect`.
#[allow(clippy::too_many_arguments)] // Plain drawing parameters that callers pass inline.
pub fn paint_pill(
    painter: &Painter,
    rect: Rect,
    tone: Tone,
    text: &str,
    font: FontId,
    dot: bool,
    dot_alpha: f32,
    icon_name: Option<&str>,
) {
    let (base, fill, ring, txt) = tone.colors();
    let r = rect.height() / 2.0;
    painter.rect_filled(rect, r, fill);
    painter.rect_stroke(rect, r, Stroke::new(1.0, ring), StrokeKind::Inside);
    let pad = if rect.height() >= 28.0 { 12.0 } else { 8.0 };
    let mut x = rect.left() + pad;
    if let Some(ic) = icon_name {
        icon::paint(
            painter,
            ic,
            Rect::from_center_size(pos2(x + 7.0, rect.center().y), Vec2::splat(14.0)),
            base,
            1.6,
        );
        x += 20.0;
    } else if dot {
        let c = pos2(x + 4.0, rect.center().y);
        let col = alpha(base, dot_alpha);
        if tone != Tone::Neutral {
            glow(painter, c, 4.0, alpha(base, dot_alpha * 0.8), 5.0);
        }
        painter.circle_filled(c, 4.0, col);
        x += 16.0;
    }
    theme::text(painter, pos2(x, rect.center().y), Align2::LEFT_CENTER, text, font, txt);
}

/// A small rectangular chip with text. Returns its rectangle.
#[allow(clippy::too_many_arguments)] // Plain drawing parameters that callers pass inline.
pub fn chip(
    painter: &Painter,
    pos: Pos2,
    anchor: Align2,
    text: &str,
    font: FontId,
    fg: Color32,
    bg: Color32,
    ring: Option<Color32>,
    pad: Vec2,
    r: f32,
) -> Rect {
    let g = theme::galley(painter, text.to_owned(), font, fg, 0.0);
    let size = g.size() + pad * 2.0;
    let rect = anchor.anchor_size(pos, size);
    painter.rect_filled(rect, r, bg);
    if let Some(ring) = ring {
        painter.rect_stroke(rect, r, Stroke::new(1.0, ring), StrokeKind::Inside);
    }
    painter.galley(rect.min + pad, g, fg);
    rect
}

/// An LED. When on it glows inside a dark ring, and when off it shows a faint fill.
pub fn led(painter: &Painter, c: Pos2, d: f32, color: Color32, on: bool) {
    let r = d / 2.0;
    if on {
        glow(painter, c, r, alpha(color, 0.55), 11.0 * d / 14.0);
        painter.circle_filled(c, r + 1.0, Color32::from_black_alpha(128));
        painter.circle_filled(c, r, color);
        painter.circle_filled(c - vec2(r * 0.3, r * 0.3), r * 0.35, alpha(Color32::WHITE, 0.45));
    } else {
        painter.circle_filled(c, r + 1.0, Color32::from_black_alpha(90));
        painter.circle_filled(c, r, alpha(color, 0.2));
        painter.circle_stroke(c, r - 0.5, Stroke::new(1.0, Color32::from_black_alpha(80)));
    }
}

/// A small status dot with an optional glow.
pub fn dot(painter: &Painter, c: Pos2, d: f32, color: Color32, glow_on: bool) {
    if glow_on {
        glow(painter, c, d / 2.0, alpha(color, 0.6), d * 0.8);
    }
    painter.circle_filled(c, d / 2.0, color);
}

/// A small bold label in capitals.
pub fn caps(painter: &Painter, pos: Pos2, anchor: Align2, text: &str, color: Color32) -> Rect {
    theme::text_sp(painter, pos, anchor, text.to_uppercase(), theme::ui(700, 10.0), color, 0.12)
}

/// A one-point vertical divider, `h` high, for a horizontal layout.
pub fn vdivider(ui: &mut Ui, h: f32, color: Color32, margin: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(1.0 + margin * 2.0, h), Sense::hover());
    ui.painter().vline(rect.center().x, rect.y_range(), Stroke::new(1.0, color));
}

// ---------------------------------------------------------------------------
// Segmented control, tabs
// ---------------------------------------------------------------------------

/// `n` equal-width cells across `inner`, `gap` apart.
fn equal_cells(inner: Rect, n: usize, gap: f32) -> impl Iterator<Item = Rect> {
    let w = (inner.width() - gap * (n as f32 - 1.0)) / n as f32;
    (0..n).map(move |i| {
        Rect::from_min_size(pos2(inner.left() + i as f32 * (w + gap), inner.top()), vec2(w, inner.height()))
    })
}

/// Equal-width segmented radio group. Returns the newly picked index.
pub fn segmented(
    ui: &mut Ui,
    id: Id,
    options: &[String],
    selected: Option<usize>,
    size: Vec2,
    well: Color32,
    enabled: bool,
) -> Option<usize> {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let t = p();
    let painter = ui.painter().clone();
    painter.rect_filled(rect, 7.0, well);
    let inner = rect.shrink(2.0);
    let n = options.len().max(1);
    let mut picked = None;
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    for ((i, label), r) in options.iter().enumerate().zip(equal_cells(inner, n, 2.0)) {
        let resp = ui.interact(r, id.with(i), sense);
        let sel = selected == Some(i);
        if sel {
            painter.rect_filled(r, 5.0, t.accent);
        } else if enabled && resp.hovered() {
            painter.rect_filled(r, 5.0, t.bg3);
        }
        let col = if sel {
            t.on_accent
        } else if enabled {
            t.mid
        } else {
            t.disabled
        };
        let font = theme::ui(if sel { 700 } else { 600 }, 12.0);
        let text = theme::ellipsize(&painter, label, font.clone(), r.width() - 6.0);
        theme::text(&painter, r.center(), Align2::CENTER_CENTER, text, font, col);
        if resp.clicked() && !sel {
            picked = Some(i);
        }
        if resp.has_focus() {
            let left = ui.input(|i| i.key_pressed(egui::Key::ArrowLeft));
            let right = ui.input(|i| i.key_pressed(egui::Key::ArrowRight));
            let cur = selected.unwrap_or(0);
            if left && cur > 0 {
                picked = Some(cur - 1);
            }
            if right && cur + 1 < n {
                picked = Some(cur + 1);
            }
        }
    }
    picked
}

/// Segmented tabs, as in the library. The selected tab is filled and its label heavier.
pub fn tabs(ui: &mut Ui, id: Id, options: &[&str], selected: usize, size: Vec2) -> Option<usize> {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let t = p();
    let painter = ui.painter().clone();
    painter.rect_filled(rect, 8.0, t.inset);
    let inner = rect.shrink(3.0);
    let n = options.len().max(1);
    let mut picked = None;
    for ((i, label), r) in options.iter().enumerate().zip(equal_cells(inner, n, 2.0)) {
        let resp = ui.interact(r, id.with(i), Sense::click());
        let sel = selected == i;
        if sel {
            painter.rect_filled(r, 6.0, t.bg3);
        } else if resp.hovered() {
            painter.rect_filled(r, 6.0, alpha(t.bg3, 0.5));
        }
        let (font, col) = if sel { (theme::ui(600, 12.5), t.hi) } else { (theme::ui(500, 12.5), t.mid) };
        theme::text(&painter, r.center(), Align2::CENTER_CENTER, *label, font, col);
        if resp.clicked() {
            picked = Some(i);
        }
    }
    picked
}

// ---------------------------------------------------------------------------
// Slider
// ---------------------------------------------------------------------------

/// Horizontal slider with a track `track_h` high, a `fill` colour and a thumb of diameter
/// `thumb_d`. With `detent` set the fill starts from the centre, for centred values.
#[allow(clippy::too_many_arguments)] // Plain drawing parameters that callers pass inline.
pub fn slider(
    ui: &mut Ui,
    id: Id,
    rect: Rect,
    raw: i64,
    range: RawRange,
    fill: Color32,
    track_h: f32,
    thumb_d: f32,
    enabled: bool,
    detent: bool,
) -> (Response, KnobEvent) {
    let sense = if enabled { Sense::click_and_drag() } else { Sense::hover() };
    let resp = ui.interact(rect, id, sense);
    let t = p();
    let track = Rect::from_center_size(rect.center(), vec2(rect.width() - thumb_d, track_h));
    let mut ev = KnobEvent::default();
    if enabled {
        // A click or drag sets the value straight from the pointer position.
        if (resp.drag_started() || resp.clicked())
            && !ui.input(|i| i.modifiers.command)
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let v = range.at(((pos.x - track.left()) / track.width()).clamp(0.0, 1.0));
            ev.begin_edit = true;
            if v != raw {
                ev.value = Some(v);
            }
            ui.data_mut(|d| d.insert_temp(resp.id.with("acc"), v as f32));
        } else {
            ev = interact_value(ui, &resp, raw, range, track.width().max(40.0), false);
        }
    }
    let v = range.norm(ev.value.unwrap_or(raw));
    let painter = faded_painter(ui, !enabled);
    painter.rect_filled(track, track_h / 2.0, t.bg3);
    let x = track.left() + track.width() * v;
    let (fx0, fx1) = if detent {
        let mid = track.center().x;
        (mid.min(x), mid.max(x))
    } else {
        (track.left(), x)
    };
    if fx1 > fx0 {
        painter.rect_filled(Rect::from_x_y_ranges(fx0..=fx1, track.y_range()), track_h / 2.0, fill);
    }
    if detent {
        painter.vline(
            track.center().x,
            (track.top() - 3.0)..=(track.bottom() + 3.0),
            Stroke::new(1.0, t.line),
        );
    }
    let c = pos2(x, track.center().y);
    painter.circle_filled(c, thumb_d / 2.0 + 3.0, alpha(t.accent, 0.35));
    painter.circle_filled(c, thumb_d / 2.0, t.hi);
    if resp.has_focus() {
        painter.circle_stroke(c, thumb_d / 2.0 + 4.0, Stroke::new(2.0, t.accent));
    }
    (hand_cursor(resp, enabled), ev)
}

// ---------------------------------------------------------------------------
// ON switch, footswitch
// ---------------------------------------------------------------------------

/// The ON button in the editor header, an LED with the label "ON". The LED shows the state, lit
/// green when on and dark when off, and the label never changes.
pub fn on_button(ui: &mut Ui, id: Id, on: bool, enabled: bool) -> Response {
    let t = p();
    let font = theme::ui(700, 12.5);
    const LS: f32 = 0.08;
    const LED_D: f32 = 10.0;
    let tw = theme::text_width(ui.painter(), ON_LABEL, font.clone(), LS);
    let size = vec2(12.0 + LED_D + 9.0 + tw + 14.0, 30.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let resp = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, on, ON_LABEL));
    let painter = ui.painter();
    if resp.hovered() && enabled {
        painter.rect_filled(rect, 8.0, t.bg3);
    } else {
        crate::paint::linear_rect(painter, rect, 8.0, theme::hex("#20242D"), theme::hex("#171A21"));
    }
    painter.rect_stroke(rect, 8.0, Stroke::new(1.0, theme::hex("#2B2F3A")), StrokeKind::Inside);
    // A faint highlight along the top, inside the ring.
    painter.hline(
        (rect.left() + 8.0)..=(rect.right() - 8.0),
        rect.top() + 1.5,
        Stroke::new(1.0, Color32::from_white_alpha(13)),
    );
    let c = pos2(rect.left() + 12.0 + LED_D / 2.0, rect.center().y);
    on_led(painter, c, LED_D, on);
    theme::text_sp(
        painter,
        pos2(c.x + LED_D / 2.0 + 9.0, rect.center().y),
        Align2::LEFT_CENTER,
        ON_LABEL,
        font,
        if on { theme::hex(ON_TEXT_ON) } else { theme::hex(ON_TEXT_OFF) },
        LS,
    );
    hand_cursor(resp, enabled)
}

/// The ON button's label, in both states.
pub const ON_LABEL: &str = "ON";
/// Label colour of the ON button, on.
pub const ON_TEXT_ON: &str = "#E6E9EE";
/// Label colour of the ON button, off.
pub const ON_TEXT_OFF: &str = "#6B7180";
/// Colours of the lit ON LED, from the centre to the rim.
pub const ON_LED_LIT: [&str; 3] = ["#C8FFDF", "#3EF08A", "#17A653"];
/// LED of the ON button, dark.
pub const ON_LED_DARK: &str = "#1E2A24";

/// The ON button's LED of diameter `d`. Lit, it has a green radial fill, a dark ring and a glow.
/// Dark, it is a flat `ON_LED_DARK` disc.
fn on_led(painter: &Painter, c: Pos2, d: f32, on: bool) {
    let r = d / 2.0;
    if on {
        glow(painter, c, r, Color32::from_rgba_unmultiplied(62, 240, 138, 217), 8.0);
        painter.circle_filled(c, r + 1.0, Color32::from_black_alpha(140));
        let stops: Vec<(f32, Color32)> =
            [0.0, 0.45, 1.0].iter().zip(ON_LED_LIT).map(|(at, h)| (*at, theme::hex(h))).collect();
        radial_disc(painter, c, r, &stops, vec2(-0.25, -0.3));
    } else {
        painter.circle_filled(c, r, theme::hex(ON_LED_DARK));
    }
}

/// A stomp footswitch with a metal nut, a domed cap and an optional letter.
pub fn footswitch(painter: &Painter, c: Pos2, d: f32, letter: &str, down: bool) {
    let r = d / 2.0;
    // Thin sectors in varying shades stand in for a conic gradient.
    let steps = 48;
    for i in 0..steps {
        let a0 = i as f32 / steps as f32 * 360.0;
        let a1 = (i + 1) as f32 / steps as f32 * 360.0;
        let k = ((a0 + 30.0).to_radians() * 2.0).cos() * 0.5 + 0.5;
        let col = mix(theme::hex("#22252B"), theme::hex("#4B4F58"), k);
        let pts = vec![c, crate::paint::polar(c, r, a0), crate::paint::polar(c, r, a1)];
        painter.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
    }
    let cap = if down { 0.65 } else { 0.73 } * r;
    let dy = if down { 1.0 } else { 4.0 };
    painter.circle_filled(c + vec2(0.0, dy * 0.5), cap + 1.0, Color32::from_black_alpha(110));
    let stops: Vec<(f32, Color32)> = [(0.0, "#FFFFFF"), (0.38, "#C3C8CF"), (1.0, "#6E747E")]
        .iter()
        .map(|(t, h)| (*t, if down { mix(theme::hex(h), Color32::BLACK, 0.18) } else { theme::hex(h) }))
        .collect();
    radial_disc(painter, c, cap, &stops, vec2(-0.3, -0.35));
    if !letter.is_empty() {
        theme::text(
            painter,
            c,
            Align2::CENTER_CENTER,
            letter,
            theme::display(700, (d * 0.37).max(9.0)),
            theme::hex("#15171C"),
        );
    }
}

// ---------------------------------------------------------------------------
// Vertical slider, horizontal scrollbar
// ---------------------------------------------------------------------------

/// Vertical level slider. `track` is the groove, which fills with the accent colour from the
/// bottom. Clicking or dragging sets the value, and the wheel and arrow keys step it.
pub fn vslider(
    ui: &mut Ui,
    id: Id,
    track: Rect,
    raw: i64,
    range: RawRange,
    enabled: bool,
) -> (Response, KnobEvent) {
    let t = p();
    let hit = track.expand2(vec2(10.0, 9.0));
    let resp = ui.interact(hit, id, if enabled { Sense::click_and_drag() } else { Sense::hover() });
    let mut ev = KnobEvent::default();
    if enabled {
        let pressed = resp.drag_started() || resp.clicked() || resp.dragged();
        if pressed && let Some(pos) = resp.interact_pointer_pos() {
            let v = range.at(((track.bottom() - pos.y) / track.height()).clamp(0.0, 1.0));
            ev.begin_edit = resp.drag_started() || resp.clicked();
            if v != raw {
                ev.value = Some(v);
            }
        } else {
            ev = interact_value(ui, &resp, raw, range, track.height(), true);
        }
    }
    let v = range.norm(ev.value.unwrap_or(raw));
    let painter = faded_painter(ui, !enabled);
    painter.rect_filled(track, track.width() / 2.0, theme::hex("#262A34"));
    let y = track.bottom() - track.height() * v;
    painter.rect_filled(
        Rect::from_x_y_ranges(track.x_range(), y..=track.bottom()),
        track.width() / 2.0,
        t.accent,
    );
    let c = pos2(track.center().x, y);
    painter.circle_filled(c, 9.0 + 3.0, alpha(t.accent, 0.35));
    thumb_shadow(&painter, c, 18.0, 2.0, 128);
    painter.circle_filled(c, 9.0, t.hi);
    if resp.has_focus() {
        painter.circle_stroke(c, 13.0, Stroke::new(2.0, t.accent));
    }
    let resp = if enabled { resp.on_hover_cursor(CursorIcon::ResizeVertical) } else { resp };
    (resp, ev)
}

/// Scroll position of content `content` wide in a viewport `view` wide. Returns the clamped
/// offset, then the thumb's length and start as fractions of the track. Content that fits gives
/// 0, 1 and 0.
pub fn hscroll(content: f32, view: f32, offset: f32) -> (f32, f32, f32) {
    if content <= view || view <= 0.0 {
        return (0.0, 1.0, 0.0);
    }
    let max = content - view;
    let off = offset.clamp(0.0, max);
    let frac = view / content;
    (off, frac, off / max * (1.0 - frac))
}

/// A horizontal scrollbar that is always shown, with an arrow button at each end and a thumb with
/// a grip. When the content fits, the thumb fills the track and does nothing. `prev` and `next`
/// are the offsets one step to the left and right, which is one slot or card. Returns the new
/// offset.
#[allow(clippy::too_many_arguments)] // Plain layout numbers that callers pass inline.
pub fn hscrollbar(
    ui: &mut Ui,
    id: Id,
    rect: Rect,
    content: f32,
    view: f32,
    offset: f32,
    prev: f32,
    next: f32,
) -> f32 {
    let t = p();
    let (mut off, frac, start) = hscroll(content, view, offset);
    let scrollable = frac < 1.0;
    let pt = ui.painter().clone();
    let btn_w = 16.0;
    let left_b = Rect::from_min_size(rect.min, vec2(btn_w, rect.height()));
    let right_b = Rect::from_min_size(pos2(rect.right() - btn_w, rect.top()), vec2(btn_w, rect.height()));
    let track = Rect::from_min_max(
        pos2(left_b.right() + 6.0, rect.center().y - 5.0),
        pos2(right_b.left() - 6.0, rect.center().y + 5.0),
    );
    for (b, name, to, tip) in
        [(left_b, "chevron-left", prev, "Scroll left"), (right_b, "chevron-right", next, "Scroll right")]
    {
        let r = ui.interact(b, id.with(name), if scrollable { Sense::click() } else { Sense::hover() });
        let col = if scrollable && r.hovered() { t.hi } else { theme::hex("#6B7180") };
        icon::paint(&pt, name, Rect::from_center_size(b.center(), Vec2::splat(12.0)), col, 1.8);
        if r.tip(tip).clicked() {
            off = to;
        }
    }
    pt.rect_filled(track, 5.0, theme::hex("#12141A"));
    pt.rect_stroke(track, 5.0, Stroke::new(1.0, theme::hex("#262A34")), StrokeKind::Inside);
    let inner = track.shrink(1.0);
    let thumb = Rect::from_min_size(
        pos2(inner.left() + inner.width() * start, inner.top()),
        vec2((inner.width() * frac).max(24.0).min(inner.width()), inner.height()),
    );
    let tresp = ui.interact(thumb, id.with("thumb"), if scrollable { Sense::drag() } else { Sense::hover() });
    let track_resp =
        ui.interact(track, id.with("track"), if scrollable { Sense::click() } else { Sense::hover() });
    if scrollable {
        if tresp.dragged() {
            off += tresp.drag_delta().x * content / inner.width();
        } else if track_resp.clicked()
            && let Some(pos) = track_resp.interact_pointer_pos()
        {
            off += if pos.x < thumb.left() {
                -view
            } else if pos.x > thumb.right() {
                view
            } else {
                0.0
            };
        }
    }
    let fill =
        if tresp.dragged() || tresp.hovered() { colours::SECONDARY_RING } else { theme::hex("#2B2F3A") };
    pt.rect_filled(thumb, 4.0, fill);
    for i in -1..=1 {
        pt.circle_filled(thumb.center() + vec2(i as f32 * 4.0, 0.0), 1.0, theme::hex("#8C93A2"));
    }
    hscroll(content, view, off).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hscroll_math() {
        // Content that fits has no offset, and the thumb fills the track.
        assert_eq!(hscroll(500.0, 800.0, 120.0), (0.0, 1.0, 0.0));
        // Content twice as wide gives a half-length thumb, and the offset stays between 0 and
        // content minus view.
        assert_eq!(hscroll(1600.0, 800.0, 0.0), (0.0, 0.5, 0.0));
        assert_eq!(hscroll(1600.0, 800.0, 400.0), (400.0, 0.5, 0.25));
        assert_eq!(hscroll(1600.0, 800.0, 9999.0), (800.0, 0.5, 0.5));
        assert_eq!(hscroll(1600.0, 800.0, -5.0), (0.0, 0.5, 0.0));
    }
}
