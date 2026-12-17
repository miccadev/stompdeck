// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — tooltips
// Copyright (C) 2026 Micca Dev
//
// Gives every tooltip in the app the same look, placement and timing. Widgets call `resp.tip`
// instead of egui's `on_hover_text`, and this module lays out the title, keycaps and detail
// lines and places the tooltip next to the widget.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Use [`TipExt::tip`] instead of `on_hover_text`.
//!
//! The timing is egui's own, with the delays set in `theme::install_style`. A tooltip appears
//! after 450 ms, or at once within 400 ms of the last one, and hides on a click, a scroll or a
//! drag. The tooltip itself is an `Area` on `Order::Tooltip`. It sits centred below the widget,
//! and flips above or shifts sideways to stay inside the window.

use std::sync::Arc;

use eframe::egui::{
    self, Area, Color32, Context, Event, Galley, Id, Order, Rect, Response, Sense, Vec2, pos2,
    text::{LayoutJob, TextFormat, TextWrapping},
    vec2,
};

use crate::css::{self, Elem};
use crate::theme::{self, no_tint, p};

/// Fill of the tooltip, and its hairline ring and drop shadows as CSS-style box shadows.
const SURFACE_BG: &str = "#262A34";
const SURFACE_SHADOW: &str =
    "inset 0 0 0 1px rgba(255,255,255,.08), 0 6px 18px rgba(0,0,0,.55), 0 1px 2px rgba(0,0,0,.4)";
/// Fill and CSS-style shadows of a keycap, with a ring and a darker bottom edge.
const CAP_BG: &str = "#14161D";
const CAP_SHADOW: &str = "inset 0 0 0 1px #2B2F3A, inset 0 -1px 0 rgba(0,0,0,.35)";

const PAD_X: f32 = 9.0;
const PAD_Y: f32 = 5.0;
const RADIUS: f32 = 6.0;
const TITLE_LINE: f32 = 16.0;
const TITLE_MAX_W: f32 = 280.0;
const DETAIL_LINE: f32 = 15.0;
const DETAIL_MAX_W: f32 = 260.0;
const KEYS_GAP: f32 = 10.0;
const KEY_GAP: f32 = 3.0;
const KEY_H: f32 = 16.0;
const DETAIL_GAP: f32 = 3.0;
/// Gap between widget and tooltip.
const GAP: f32 = 8.0;
/// Margin the tooltip keeps from the window edges.
const MARGIN: f32 = 8.0;
/// Fade-in time in seconds. Reduce motion turns the fade off.
const FADE_S: f64 = 0.1;
/// Height of a one-line tooltip.
#[cfg(test)]
const SINGLE_LINE_H: f32 = PAD_Y * 2.0 + TITLE_LINE;

/// What a tooltip says. Build it with [`Tip::new`] or from a string, then the builder methods.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tip {
    /// A single line that ends in an ellipsis when it is too long.
    pub title: String,
    /// Keycaps after the title, such as "Ctrl" and "S".
    pub keys: Vec<String>,
    /// Dimmer text under the title, which wraps. `\n` starts a new line.
    pub detail: Option<String>,
    /// For chain blocks, the family dot colour and the on or off state shown as a tag. A `None`
    /// state shows no tag.
    pub chain: Option<(Color32, Option<bool>)>,
    /// Prefer a place above the widget. Gear knobs use it so the tooltip clears the pointer.
    pub above: bool,
}

impl Tip {
    /// A tooltip with a title only.
    pub fn new(title: impl Into<String>) -> Self {
        Self { title: title.into(), ..Default::default() }
    }
    /// Sets the keycaps, as in `keys(&["Ctrl", "S"])`.
    pub fn keys(mut self, keys: &[&str]) -> Self {
        self.keys = keys.iter().map(|k| (*k).to_owned()).collect();
        self
    }
    /// Sets the keycaps from a shortcut string such as "Ctrl+Shift+S" or "Ctrl F".
    pub fn shortcut(mut self, s: &str) -> Self {
        self.keys = split_keys(s).into_iter().map(str::to_owned).collect();
        self
    }
    /// Adds dimmer detail text. An empty string adds nothing.
    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        let d = detail.into();
        self.detail = (!d.is_empty()).then_some(d);
        self
    }
    /// Adds the block family's dot and an ON or OFF tag. A `None` state shows no tag.
    pub fn chain(mut self, family: Color32, on: Option<bool>) -> Self {
        self.chain = Some((family, on));
        self
    }
    /// Prefer a place above the widget.
    pub fn above(mut self) -> Self {
        self.above = true;
        self
    }
}

/// Splits a shortcut string into its keys at plus signs and spaces.
fn split_keys(s: &str) -> Vec<&str> {
    s.split(['+', ' ']).filter(|k| !k.is_empty()).collect()
}

/// The first line of a plain string is the title and the rest is the detail.
impl From<&str> for Tip {
    fn from(s: &str) -> Self {
        match s.split_once('\n') {
            Some((t, d)) => Tip::new(t).detail(d),
            None => Tip::new(s),
        }
    }
}
impl From<String> for Tip {
    fn from(s: String) -> Self {
        Tip::from(s.as_str())
    }
}
impl From<&String> for Tip {
    fn from(s: &String) -> Self {
        Tip::from(s.as_str())
    }
}

/// Adds a tooltip to a response, as in `resp.tip("Save")` or
/// `resp.tip(Tip::new("Store").keys(&["Ctrl", "S"]))`.
pub trait TipExt {
    fn tip(self, tip: impl Into<Tip>) -> Response;
}

impl TipExt for Response {
    fn tip(self, tip: impl Into<Tip>) -> Response {
        show(self, tip.into())
    }
}

/// Where a tooltip of `size` goes for `widget` inside `screen`. It sits centred below the widget,
/// or above with `prefer_above`, and flips to the other side when it would leave the window and
/// the other side has room. It then shifts sideways to stay inside the margin.
fn place(widget: Rect, size: Vec2, screen: Rect, prefer_above: bool) -> Rect {
    let below = widget.bottom() + GAP;
    let above = widget.top() - GAP - size.y;
    let fits_below = below + size.y <= screen.bottom() - MARGIN;
    let fits_above = above >= screen.top() + MARGIN;
    let y = match (prefer_above, fits_above, fits_below) {
        (true, true, _) | (true, false, false) => above,
        (true, false, true) => below,
        (false, _, true) | (false, false, false) => below,
        (false, true, false) => above,
    };
    let lo = screen.left() + MARGIN;
    let hi = (screen.right() - MARGIN - size.x).max(lo);
    let x = (widget.center().x - size.x / 2.0).clamp(lo, hi);
    Rect::from_min_size(pos2(x, y), size)
}

/// Laid-out contents of one tooltip.
struct Laid {
    size: Vec2,
    title: Arc<Galley>,
    keys: Vec<(Arc<Galley>, f32)>,
    on_tag: Option<Arc<Galley>>,
    detail: Option<Arc<Galley>>,
    dot: Option<Color32>,
}

fn job(
    text: &str,
    font: egui::FontId,
    color: Color32,
    line_h: f32,
    wrap: f32,
    max_rows: usize,
    ls: f32,
) -> LayoutJob {
    let mut j = LayoutJob::single_section(
        text.to_owned(),
        TextFormat {
            font_id: font,
            color,
            line_height: Some(line_h),
            extra_letter_spacing: ls,
            ..Default::default()
        },
    );
    j.wrap =
        TextWrapping { max_width: wrap, max_rows, break_anywhere: false, overflow_character: Some('…') };
    j
}

fn lay_out(ctx: &Context, t: &Tip) -> Laid {
    let pal = p();
    let lay = |j: LayoutJob| ctx.fonts_mut(|f| f.layout_job(j));
    let title_weight = if t.chain.is_some() { 600 } else { 500 };
    let title = lay(job(&t.title, theme::ui(title_weight, 12.5), pal.hi, TITLE_LINE, TITLE_MAX_W, 1, 0.0));
    let keys: Vec<(Arc<Galley>, f32)> = t
        .keys
        .iter()
        .map(|k| {
            let g = lay(job(k, theme::mono(500, 10.5), pal.mid, KEY_H, f32::INFINITY, 1, 0.0));
            let w = (g.size().x + 8.0).max(16.0);
            (g, w)
        })
        .collect();
    let on_tag = t.chain.and_then(|(_, on)| on).map(|on| {
        let (s, c) = if on { ("ON", pal.on) } else { ("OFF", pal.tertiary) };
        lay(job(s, theme::ui(600, 10.0), c, 14.0, f32::INFINITY, 1, 0.08 * 10.0))
    });
    let detail = t
        .detail
        .as_ref()
        .map(|d| lay(job(d, theme::ui(400, 11.5), pal.mid, DETAIL_LINE, DETAIL_MAX_W, usize::MAX, 0.0)));
    let dot = t.chain.map(|(c, _)| c);

    let mut row = title.size().x;
    if dot.is_some() {
        row += 8.0 + 6.0;
    }
    if !keys.is_empty() {
        row += KEYS_GAP + keys.iter().map(|k| k.1).sum::<f32>() + KEY_GAP * (keys.len() - 1) as f32;
    }
    if let Some(g) = &on_tag {
        row += 6.0 + g.size().x + 0.8; // letter spacing after the last glyph too
    }
    let mut w = row;
    let mut h = TITLE_LINE;
    if let Some(g) = &detail {
        w = w.max(g.size().x);
        h += DETAIL_GAP + g.size().y;
    }
    Laid { size: vec2(w + 2.0 * PAD_X, h + 2.0 * PAD_Y), title, keys, on_tag, detail, dot }
}

/// Size of the tooltip `t`, for the layout tests.
#[cfg(test)]
fn size_of(ctx: &Context, t: &Tip) -> Vec2 {
    lay_out(ctx, t).size
}

fn paint(painter: &egui::Painter, rect: Rect, l: &Laid) {
    let snap = |v: f32| crate::paint::snap(painter, v);
    css::element(painter, &Elem::new(rect, [RADIUS; 4], 1.0), SURFACE_BG, SURFACE_SHADOW, no_tint);
    let mut x = rect.left() + PAD_X;
    let top = rect.top() + PAD_Y;
    let row_mid = top + TITLE_LINE / 2.0;
    if let Some(c) = l.dot {
        painter.rect_filled(Rect::from_center_size(pos2(x + 4.0, row_mid), Vec2::splat(8.0)), 2.0, c);
        x += 8.0 + 6.0;
    }
    painter.galley(pos2(snap(x), snap(top)), l.title.clone(), Color32::PLACEHOLDER);
    x += l.title.size().x;
    if !l.keys.is_empty() {
        x += KEYS_GAP;
        for (g, w) in &l.keys {
            let cap = Rect::from_min_size(pos2(x, row_mid - KEY_H / 2.0), vec2(*w, KEY_H));
            css::element(painter, &Elem::new(cap, [4.0; 4], 1.0), CAP_BG, CAP_SHADOW, no_tint);
            let gp = pos2(cap.center().x - g.size().x / 2.0, cap.top() + (KEY_H - g.size().y) / 2.0);
            painter.galley(pos2(snap(gp.x), snap(gp.y)), g.clone(), Color32::PLACEHOLDER);
            x += w + KEY_GAP;
        }
    }
    if let Some(g) = &l.on_tag {
        let gx = x + 6.0;
        painter.galley(pos2(snap(gx), snap(row_mid - g.size().y / 2.0)), g.clone(), Color32::PLACEHOLDER);
    }
    if let Some(g) = &l.detail {
        let y = top + TITLE_LINE + DETAIL_GAP;
        painter.galley(pos2(snap(rect.left() + PAD_X), snap(y)), g.clone(), Color32::PLACEHOLDER);
    }
}

/// Per-context tooltip state.
#[derive(Clone, Copy, Default)]
struct State {
    /// Widget whose tooltip is showing, and since when, for the fade-in.
    shown: Option<(Id, f64)>,
    /// Widget whose tooltip a key press hid, until the pointer leaves it.
    suppressed: Option<Id>,
    reduce_motion: bool,
}

fn state_id() -> Id {
    Id::unique("stompdeck-tooltip-state")
}

/// Called by the app once per frame. Reduce motion turns the fade off.
pub fn set_reduce_motion(ctx: &Context, on: bool) {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<State>(state_id()).reduce_motion = on);
}

/// Shows `t` for `resp` when egui's tooltip timing says so, on enabled and disabled widgets alike.
fn show(resp: Response, t: Tip) -> Response {
    let ctx = resp.ctx.clone();
    let mut st: State = ctx.data(|d| d.get_temp(state_id())).unwrap_or_default();
    let key_pressed = ctx.input(|i| i.events.iter().any(|e| matches!(e, Event::Key { pressed: true, .. })));
    let pointer_here = resp.contains_pointer() || ctx.rect_contains_pointer(resp.layer_id, resp.rect);
    if st.suppressed == Some(resp.id) && !pointer_here {
        st.suppressed = None;
    }
    if key_pressed && pointer_here {
        st.suppressed = Some(resp.id);
    }
    let pressed = ctx.input(|i| i.pointer.any_down());
    let open = st.suppressed != Some(resp.id)
        && !pressed
        && egui::Tooltip::should_show_tooltip(&resp, false)
        && pointer_here;
    if !open {
        if st.shown.is_some_and(|(id, _)| id == resp.id) {
            st.shown = None;
        }
        ctx.data_mut(|d| d.insert_temp(state_id(), st));
        return resp;
    }
    let now = ctx.input(|i| i.time);
    let since = match st.shown {
        Some((id, t0)) if id == resp.id => t0,
        _ => now,
    };
    st.shown = Some((resp.id, since));
    ctx.data_mut(|d| d.insert_temp(state_id(), st));

    let laid = lay_out(&ctx, &t);
    let screen = ctx.content_rect();
    let mut rect = place(resp.rect, laid.size, screen, t.above);
    let ppp = ctx.pixels_per_point();
    rect = rect.translate(vec2(
        (rect.min.x * ppp).round() / ppp - rect.min.x,
        (rect.min.y * ppp).round() / ppp - rect.min.y,
    ));
    let alpha = if st.reduce_motion { 1.0 } else { ((now - since) / FADE_S).clamp(0.0, 1.0) as f32 };
    if alpha < 1.0 {
        ctx.request_repaint();
    }
    // Use the same area id as egui's own tooltip, so `is_tooltip_open` and the grace time work.
    let area_id = egui::Tooltip::tooltip_id(resp.id, 0);
    Area::new(area_id)
        .order(Order::Tooltip)
        .fixed_pos(rect.min)
        .interactable(false)
        .constrain(false)
        .fade_in(false)
        .show(&ctx, |ui| {
            ui.multiply_opacity(alpha);
            let (r, _) = ui.allocate_exact_size(rect.size(), Sense::hover());
            paint(ui.painter(), r, &laid);
        });
    remember_tooltip_shown(&ctx, now);
    resp
}

/// Feeds egui's grace timer, so the next tooltip shows at once. egui reads the timer through
/// `Tooltip::seconds_since_last_tooltip` but sets it only for its own tooltips, so this writes
/// egui's key, spelling included. A test checks the key against egui's reader.
fn remember_tooltip_shown(ctx: &Context, now: f64) {
    ctx.data_mut(|d| d.insert_temp::<f64>(Id::unique("when_was_a_toolip_last_shown"), now));
}

/// Where a tooltip for `widget` would go in the window `screen`, for the layout tests.
#[cfg(test)]
fn rect_for(ctx: &Context, widget: Rect, screen: Rect, t: &Tip) -> Rect {
    place(widget, lay_out(ctx, t).size, screen, t.above)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// egui still keeps its grace timer under the key this module writes. If egui renames it,
    /// this fails instead of the grace time breaking unnoticed.
    #[test]
    fn the_grace_timer_key_is_egui_s() {
        let ctx = Context::default();
        assert_eq!(egui::Tooltip::seconds_since_last_tooltip(&ctx), f32::INFINITY);
        let now = ctx.input(|i| i.time);
        remember_tooltip_shown(&ctx, now - 0.25);
        assert!((egui::Tooltip::seconds_since_last_tooltip(&ctx) - 0.25).abs() < 1e-3);
    }
    use eframe::egui::Pos2;

    fn ctx() -> Context {
        let ctx = Context::default();
        theme::install_fonts(&ctx);
        theme::install_style(&ctx);
        // Fonts load on the first pass. There is no renderer to upload the textures to.
        let mut out = ctx.run_ui(Default::default(), |_| {});
        out.textures_delta.clear();
        ctx
    }

    const SCREEN: Rect = Rect { min: Pos2::ZERO, max: Pos2 { x: 1440.0, y: 900.0 } };

    #[test]
    fn single_line_is_26_high() {
        let ctx = ctx();
        let s = size_of(&ctx, &Tip::new("About Stompdeck Editor"));
        assert_eq!(s.y, SINGLE_LINE_H);
        assert_eq!(SINGLE_LINE_H, 26.0);
        let k = size_of(&ctx, &Tip::new("Store").keys(&["Ctrl", "S"]));
        assert_eq!(k.y, 26.0, "keycaps sit inside the title row");
        assert!(k.x > s.x / 4.0);
    }

    #[test]
    fn below_centred_gap_8() {
        let ctx = ctx();
        let w = Rect::from_min_size(pos2(600.0, 10.0), vec2(32.0, 32.0));
        let r = rect_for(&ctx, w, SCREEN, &Tip::new("Settings").keys(&["Ctrl", ","]));
        assert_eq!(r.top(), w.bottom() + GAP);
        assert!((r.center().x - w.center().x).abs() <= 1.0);
        assert_eq!(r.height(), 26.0);
    }

    #[test]
    fn flips_above_at_the_bottom_edge() {
        let ctx = ctx();
        let w = Rect::from_min_size(pos2(600.0, 870.0), vec2(80.0, 24.0));
        let r = rect_for(&ctx, w, SCREEN, &Tip::new("Console").keys(&["Ctrl", "`"]));
        assert_eq!(r.bottom(), w.top() - GAP);
        assert!(r.bottom() <= SCREEN.bottom() - MARGIN);
    }

    #[test]
    fn knobs_prefer_above_and_flip_below_at_the_top() {
        let ctx = ctx();
        let w = Rect::from_min_size(pos2(300.0, 400.0), vec2(56.0, 56.0));
        let r = rect_for(
            &ctx,
            w,
            SCREEN,
            &Tip::new("Time · 0.365 s").detail("0.010–5.000 s · drag, wheel or ←/→").above(),
        );
        assert_eq!(r.bottom(), w.top() - GAP);
        let top = Rect::from_min_size(pos2(300.0, 20.0), vec2(56.0, 56.0));
        let r = rect_for(&ctx, top, SCREEN, &Tip::new("Gain").above());
        assert_eq!(r.top(), top.bottom() + GAP);
    }

    #[test]
    fn stays_8_inside_the_window() {
        let ctx = ctx();
        let tip = Tip::new("Edits stay in the editor · click to turn on");
        for x in [0.0, 1430.0] {
            let w = Rect::from_min_size(pos2(x, 100.0), vec2(10.0, 10.0));
            let r = rect_for(&ctx, w, SCREEN, &tip);
            assert!(r.left() >= MARGIN && r.right() <= SCREEN.right() - MARGIN, "{r:?}");
        }
    }

    #[test]
    fn detail_stacks_under_the_title() {
        let ctx = ctx();
        let d = size_of(&ctx, &Tip::new("Time · 0.365 s").detail("0.010–5.000 s · drag, wheel or ←/→"));
        assert_eq!(d.y, 26.0 + DETAIL_GAP + DETAIL_LINE);
        let long = "a long detail text that has to wrap because it is much wider than the two hundred and sixty pixels";
        let w = size_of(&ctx, &Tip::new("x").detail(long));
        assert!(w.x <= DETAIL_MAX_W + 2.0 * PAD_X + 0.5, "detail wraps at 260: {w:?}");
        assert!(w.y > 26.0 + DETAIL_GAP + DETAIL_LINE, "wrapped to 2+ lines");
    }

    #[test]
    fn shortcuts_become_keycaps() {
        assert_eq!(split_keys("Ctrl+Shift+S"), ["Ctrl", "Shift", "S"]);
        assert_eq!(split_keys("Ctrl F"), ["Ctrl", "F"]);
        assert_eq!(split_keys("Ctrl+,"), ["Ctrl", ","]);
        assert!(split_keys("").is_empty());
    }

    #[test]
    fn strings_split_title_and_detail() {
        assert_eq!(Tip::from("A\nB\nC"), Tip::new("A").detail("B\nC"));
        assert_eq!(Tip::from("A"), Tip::new("A"));
    }
}
