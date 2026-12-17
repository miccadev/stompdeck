// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — colours, fonts, egui style and text helpers
// Copyright (C) 2026 Micca Dev
//
// The palette from assets/tokens/colors.json, the embedded fonts, the egui style, a little colour
// maths and helpers for placing text.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Colours, fonts and the egui style. Call [`install_fonts`] and [`install_style`] once at
//! start-up and read colours from [`p`].

use std::sync::{Arc, OnceLock};

use egui::{
    self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Galley, Painter,
    Pos2, Rect, Shadow, Stroke, TextStyle, Vec2,
    epaint::text::{FontTweak, LayoutJob, TextFormat, VariationCoords},
    pos2,
};
use serde_json::Value;

const COLORS_JSON: &str = include_str!("../../../assets/tokens/colors.json");

// ---------------------------------------------------------------------------
// Palette
// ---------------------------------------------------------------------------

/// Every colour of the app's interface, read once from colors.json.
#[derive(Debug, Clone)]
pub struct Palette {
    /// Window background, the darkest surface.
    pub bg0: Color32,
    /// Cards and panels on the background.
    pub bg1: Color32,
    /// Raised panels and boxes inside cards.
    pub bg2: Color32,
    /// Tracks, wells and pressed controls.
    pub bg3: Color32,
    /// Sunken fields such as text boxes and lists.
    pub inset: Color32,
    /// The log console's background.
    pub console: Color32,
    /// The toolbar band.
    pub toolbar: Color32,
    /// Standard outlines and dividers.
    pub line: Color32,
    /// Faint outlines of quiet boxes.
    pub line_soft: Color32,
    /// Lines between list rows.
    pub line_row: Color32,

    /// Main text.
    pub hi: Color32,
    /// Secondary text.
    pub mid: Color32,
    /// Help and hint text.
    pub tertiary: Color32,
    /// Quiet text such as captions and step labels.
    pub lo: Color32,
    /// Text of disabled controls.
    pub disabled: Color32,
    /// Text on an accent fill.
    pub on_accent: Color32,
    /// Text on a danger fill.
    pub on_danger: Color32,
    /// Text on a signal fill.
    pub on_signal: Color32,

    /// The orange accent for primary buttons and selection.
    pub accent: Color32,
    /// Lighter accent for text and hover.
    pub accent_light: Color32,
    /// Translucent accent wash behind selected items.
    pub accent_tint: Color32,
    /// Accent outline of selected and focused items.
    pub accent_ring: Color32,
    /// Accent glow around lit items.
    pub accent_glow: Color32,

    /// The cyan signal colour for cables and live values.
    pub signal: Color32,
    /// Translucent signal wash.
    pub signal_tint: Color32,
    /// Dimmed signal for quiet lines.
    pub signal_dim: Color32,

    /// Green for things that are on, such as LEDs, and for success.
    pub on: Color32,
    /// Green text.
    pub on_text: Color32,
    /// Translucent green wash.
    pub on_tint: Color32,
    /// Green outline.
    pub on_ring: Color32,

    /// Amber of warnings.
    pub warn: Color32,
    /// Amber text.
    pub warn_text: Color32,
    /// Translucent amber wash.
    pub warn_tint: Color32,
    /// Amber outline.
    pub warn_ring: Color32,
    /// Soft amber of something running or waiting, such as a running app, a pending update or the
    /// search for the unit.
    pub warn_running: Color32,

    /// Red of errors and destructive actions.
    pub danger: Color32,
    /// Pale red text on dark red.
    pub danger_text: Color32,
    /// Lighter red for text on the background.
    pub danger_light: Color32,
    /// Translucent red wash.
    pub danger_tint: Color32,
    /// Red outline.
    pub danger_ring: Color32,

    /// Icons and the text of plain buttons.
    pub icon: Color32,

    /// Console tag: sent to the unit.
    pub tag_tx: Color32,
    /// Console tag: received from the unit.
    pub tag_rx: Color32,
    /// Console tag: link events.
    pub tag_lnk: Color32,
    /// Console tag: messages.
    pub tag_msg: Color32,
    /// Console tag: information.
    pub tag_inf: Color32,
    /// Console tag: warnings.
    pub tag_wrn: Color32,
    /// Console tag: errors.
    pub tag_err: Color32,
    /// Console text.
    pub console_text: Color32,

    /// Pedalboard surface, top of its gradient.
    pub board_top: Color32,
    /// Pedalboard surface, bottom of its gradient.
    pub board_bottom: Color32,
    /// Dot grid on the pedalboard.
    pub board_dot: Color32,

    family: Vec<(String, Color32)>,
    family_text: Vec<(String, Color32)>,
}

/// The palette, parsed on first use.
pub fn p() -> &'static Palette {
    static P: OnceLock<Palette> = OnceLock::new();
    P.get_or_init(|| Palette::from_json(COLORS_JSON))
}

/// Parses `#RGB`, `#RRGGBB`, `#RRGGBBAA` or `rgba(r,g,b,a)` into a premultiplied colour.
pub fn parse_color(s: &str) -> Option<Color32> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix('#') {
        let n = u32::from_str_radix(hex, 16).ok()?;
        return match hex.len() {
            3 => {
                let d = |k: u32| ((n >> k) & 0xF) as u8 * 17;
                Some(Color32::from_rgb(d(8), d(4), d(0)))
            }
            6 => Some(Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)),
            8 => Some(Color32::from_rgba_unmultiplied(
                (n >> 24) as u8,
                (n >> 16) as u8,
                (n >> 8) as u8,
                n as u8,
            )),
            _ => None,
        };
    }
    let inner = s.strip_prefix("rgba(")?.strip_suffix(')')?;
    let parts: Vec<f32> = inner.split(',').map(|x| x.trim().parse::<f32>()).collect::<Result<_, _>>().ok()?;
    let [r, g, b, a] = parts[..] else { return None };
    Some(Color32::from_rgba_unmultiplied(r as u8, g as u8, b as u8, (a * 255.0).round() as u8))
}

/// Colour from a literal in the code. Panics if the literal is malformed.
pub fn hex(s: &str) -> Color32 {
    parse_color(s).unwrap_or_else(|| panic!("{s} is not a valid colour"))
}

impl Palette {
    fn from_json(json: &str) -> Self {
        let v: Value = serde_json::from_str(json).expect("colors.json is not valid");
        let c = |group: &str, key: &str| -> Color32 {
            v.get(group)
                .and_then(|g| g.get(key))
                .and_then(Value::as_str)
                .and_then(parse_color)
                .unwrap_or_else(|| panic!("colors.json has no colour {group}.{key}"))
        };
        let map = |group: &str| -> Vec<(String, Color32)> {
            v.get(group)
                .and_then(Value::as_object)
                .map(|o| o.iter().filter_map(|(k, x)| Some((k.clone(), parse_color(x.as_str()?)?))).collect())
                .unwrap_or_default()
        };
        Self {
            bg0: c("surface", "bg0"),
            bg1: c("surface", "bg1"),
            bg2: c("surface", "bg2"),
            bg3: c("surface", "bg3"),
            inset: c("surface", "inset"),
            console: c("surface", "console"),
            toolbar: c("surface", "toolbar"),
            line: c("surface", "line"),
            line_soft: c("surface", "line_soft"),
            line_row: c("surface", "line_row"),
            hi: c("text", "hi"),
            mid: c("text", "mid"),
            tertiary: c("text", "tertiary"),
            lo: c("text", "lo"),
            disabled: c("text", "disabled"),
            on_accent: c("text", "on_accent"),
            on_danger: c("text", "on_danger"),
            on_signal: c("text", "on_signal"),
            accent: c("accent", "base"),
            accent_light: c("accent", "light"),
            accent_tint: c("accent", "tint"),
            accent_ring: c("accent", "ring"),
            accent_glow: c("accent", "glow"),
            signal: c("signal", "base"),
            signal_tint: c("signal", "tint"),
            signal_dim: c("signal", "dim"),
            on: c("on", "base"),
            on_text: c("on", "text"),
            on_tint: c("on", "tint"),
            on_ring: c("on", "ring"),
            warn: c("warn", "base"),
            warn_text: c("warn", "text"),
            warn_tint: c("warn", "tint"),
            warn_running: c("warn", "running"),
            warn_ring: c("warn", "ring"),
            danger: c("danger", "base"),
            danger_text: c("danger", "text"),
            danger_light: c("danger", "light"),
            danger_tint: c("danger", "tint"),
            danger_ring: c("danger", "ring"),
            icon: c("console_tags", "MSG"),
            tag_tx: c("console_tags", "TX"),
            tag_rx: c("console_tags", "RX"),
            tag_lnk: c("console_tags", "LNK"),
            tag_msg: c("console_tags", "MSG"),
            tag_inf: c("console_tags", "INF"),
            tag_wrn: c("console_tags", "WRN"),
            tag_err: c("console_tags", "ERR"),
            console_text: c("console_tags", "text"),
            board_top: c("board", "surface_top"),
            board_bottom: c("board", "surface_bottom"),
            board_dot: c("board", "dot_grid"),
            family: map("family"),
            family_text: map("family_text"),
        }
    }

    /// Colour of an effect family, looked up by catalogue block name such as `wah` or `mod`.
    pub fn family(&self, block: &str) -> Color32 {
        self.family.iter().find(|(k, _)| k == block).map_or(self.tertiary, |(_, c)| *c)
    }

    /// Text colour for a family label. Falls back to the family colour.
    pub fn family_text(&self, block: &str) -> Color32 {
        self.family_text.iter().find(|(k, _)| k == block).map_or_else(|| self.family(block), |(_, c)| *c)
    }
}

/// Display name of a catalogue block.
pub fn family_label(block: &str) -> &'static str {
    match block {
        "wah" => "Wah",
        "compressor" => "Compressor",
        "distortion" => "Drive",
        "amp" => "Amp",
        "cabinet" => "Cabinet",
        "eq" => "EQ",
        "gate" => "Gate",
        "volume" => "Volume",
        "mod" => "Modulation",
        "delay" => "Delay",
        "reverb" => "Reverb",
        _ => "Block",
    }
}

/// Short display name for the signal-chain tooltip.
pub fn family_short(block: &str) -> &'static str {
    match block {
        "compressor" => "Comp",
        "mod" => "Mod",
        other => family_label(other),
    }
}

// ---------------------------------------------------------------------------
// Colour maths
// ---------------------------------------------------------------------------

/// Scales the opacity of a premultiplied colour.
pub fn alpha(c: Color32, a: f32) -> Color32 {
    c.gamma_multiply(a.clamp(0.0, 1.0))
}

/// Blends linearly in sRGB space, which is close enough for interface tints.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

/// Greys out gear that is switched off by cutting saturation to 22% and brightness to 60%.
pub fn bypass(c: Color32) -> Color32 {
    let luma = 0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32;
    let f = |x: u8| ((luma + (x as f32 - luma) * 0.22) * 0.6).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_premultiplied(f(c.r()), f(c.g()), f(c.b()), c.a())
}

/// Leaves the colour as it is, for gear that is on.
pub fn no_tint(c: Color32) -> Color32 {
    c
}

/// Colour transform the gear painters apply, either [`no_tint`] or [`bypass`].
pub type Tint = fn(Color32) -> Color32;

// ---------------------------------------------------------------------------
// Fonts
// ---------------------------------------------------------------------------

const INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter.ttf");
const SPACE_GROTESK: &[u8] = include_bytes!("../../../assets/fonts/SpaceGrotesk.ttf");
const JETBRAINS_MONO: &[u8] = include_bytes!("../../../assets/fonts/JetBrainsMono.ttf");
const BIG_SHOULDERS: &[u8] = include_bytes!("../../../assets/fonts/BigShoulders.ttf");
const DAMION: &[u8] = include_bytes!("../../../assets/fonts/Damion.ttf");

/// Each variable font with its family prefix and weights. Every weight becomes its own egui
/// family, set through the font's `wght` axis.
const FACES: &[(&str, &[u8], &[u16])] = &[
    ("inter", INTER, &[400, 500, 600, 700]),
    ("grotesk", SPACE_GROTESK, &[500, 600, 700]),
    ("mono", JETBRAINS_MONO, &[400, 500, 600, 700]),
    ("shoulders", BIG_SHOULDERS, &[600, 700, 800]),
];

fn family_name(prefix: &str, weight: u16) -> String {
    format!("{prefix}-{weight}")
}

/// Registers the embedded fonts, one named family per face and weight. egui's own fonts stay as
/// glyph fallbacks, and Inter and JetBrains Mono become the default families.
pub fn install_fonts(ctx: &egui::Context) {
    let mut defs = FontDefinitions::default();
    // egui's default fonts supply arrows and symbols that the embedded fonts lack.
    let fallback_prop = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let fallback_mono = defs.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();

    for (prefix, bytes, weights) in FACES {
        for &w in *weights {
            let name = family_name(prefix, w);
            let data = FontData::from_static(bytes).tweak(FontTweak {
                coords: VariationCoords::new([("wght", w as f32)]),
                ..Default::default()
            });
            defs.font_data.insert(name.clone(), Arc::new(data));
            let mut list = vec![name.clone()];
            list.extend(if *prefix == "mono" { fallback_mono.clone() } else { fallback_prop.clone() });
            defs.families.insert(FontFamily::Name(name.into()), list);
        }
    }
    defs.font_data.insert("damion".into(), Arc::new(FontData::from_static(DAMION)));
    let mut list = vec!["damion".to_owned()];
    list.extend(fallback_prop.clone());
    defs.families.insert(FontFamily::Name("damion".into()), list);

    let mut prop = vec![family_name("inter", 400)];
    prop.extend(fallback_prop);
    defs.families.insert(FontFamily::Proportional, prop);
    let mut mono = vec![family_name("mono", 400)];
    mono.extend(fallback_mono);
    defs.families.insert(FontFamily::Monospace, mono);

    ctx.set_fonts(defs);
}

fn named(prefix: &str, weight: u16, size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(family_name(prefix, weight).into()))
}

/// Inter at 400, 500, 600 or 700.
pub fn ui(weight: u16, size: f32) -> FontId {
    named("inter", weight, size)
}
/// Space Grotesk, for headings, at 500, 600 or 700.
pub fn display(weight: u16, size: f32) -> FontId {
    named("grotesk", weight, size)
}
/// JetBrains Mono at 400, 500, 600 or 700.
pub fn mono(weight: u16, size: f32) -> FontId {
    named("mono", weight, size)
}
/// Big Shoulders Display, for pedal lettering, at 600, 700 or 800.
pub fn gear(weight: u16, size: f32) -> FontId {
    named("shoulders", weight, size)
}
/// Damion, the script face on vintage amps.
pub fn script(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("damion".into()))
}

// ---------------------------------------------------------------------------
// Visuals
// ---------------------------------------------------------------------------

/// Sets egui's dark style from the palette, with the app's spacing, tooltip timing and text styles.
pub fn install_style(ctx: &egui::Context) {
    let t = p();
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        let mut v = egui::Visuals::dark();
        v.panel_fill = t.bg1;
        v.window_fill = t.bg1;
        v.window_stroke = Stroke::new(1.0, t.line);
        v.extreme_bg_color = t.inset;
        v.text_edit_bg_color = Some(t.inset);
        v.faint_bg_color = t.bg2;
        v.hyperlink_color = t.signal;
        v.warn_fg_color = t.warn;
        v.error_fg_color = t.danger;
        v.override_text_color = None;
        v.window_corner_radius = CornerRadius::same(16);
        v.menu_corner_radius = CornerRadius::same(8);
        v.window_shadow =
            Shadow { offset: [0, 30], blur: 60, spread: 0, color: Color32::from_black_alpha(153) };
        v.popup_shadow =
            Shadow { offset: [0, 12], blur: 24, spread: 0, color: Color32::from_black_alpha(102) };
        v.selection.bg_fill = t.accent;
        v.selection.stroke = Stroke::new(1.0, t.on_accent);
        v.slider_trailing_fill = true;
        let r = CornerRadius::same(6);
        let w = &mut v.widgets;
        w.noninteractive.bg_fill = t.bg1;
        w.noninteractive.weak_bg_fill = t.bg1;
        w.noninteractive.bg_stroke = Stroke::new(1.0, t.line_soft);
        w.noninteractive.fg_stroke = Stroke::new(1.0, t.mid);
        w.noninteractive.corner_radius = r;
        w.inactive.bg_fill = t.bg2;
        w.inactive.weak_bg_fill = t.bg2;
        w.inactive.bg_stroke = Stroke::new(1.0, t.line);
        w.inactive.fg_stroke = Stroke::new(1.0, t.icon);
        w.inactive.corner_radius = r;
        w.hovered.bg_fill = t.bg3;
        w.hovered.weak_bg_fill = t.bg3;
        w.hovered.bg_stroke = Stroke::new(1.0, t.line);
        w.hovered.fg_stroke = Stroke::new(1.0, t.hi);
        w.hovered.corner_radius = r;
        w.active.bg_fill = t.bg3;
        w.active.weak_bg_fill = t.bg3;
        w.active.bg_stroke = Stroke::new(1.0, t.accent);
        w.active.fg_stroke = Stroke::new(1.0, t.accent);
        w.active.corner_radius = r;
        w.open.bg_fill = t.bg3;
        w.open.weak_bg_fill = t.bg3;
        w.open.bg_stroke = Stroke::new(1.0, t.line);
        w.open.fg_stroke = Stroke::new(1.0, t.hi);
        w.open.corner_radius = r;
        style.visuals = v;

        style.spacing.item_spacing = Vec2::new(8.0, 8.0);
        style.spacing.button_padding = Vec2::new(12.0, 6.0);
        style.spacing.interact_size.y = 28.0;
        style.spacing.menu_margin = egui::Margin::same(6);
        style.spacing.window_margin = egui::Margin::same(22);
        style.interaction.tooltip_delay = 0.45;
        style.interaction.tooltip_grace_time = 0.4;
        style.spacing.tooltip_width = 260.0;

        style.text_styles = [
            (TextStyle::Body, ui(400, 13.0)),
            (TextStyle::Button, ui(600, 13.0)),
            (TextStyle::Small, ui(400, 12.0)),
            (TextStyle::Monospace, mono(400, 13.0)),
            (TextStyle::Heading, display(700, 18.0)),
        ]
        .into();
        style.animation_time = 0.15;
    });
}

// ---------------------------------------------------------------------------
// Text helpers
// ---------------------------------------------------------------------------

/// Lays out one line of text. `tracking_em` adds letter spacing in ems.
pub fn galley(
    painter: &Painter,
    text: impl Into<String>,
    font: FontId,
    color: Color32,
    tracking_em: f32,
) -> Arc<Galley> {
    let size = font.size;
    let job = LayoutJob::single_section(
        text.into(),
        TextFormat { font_id: font, color, extra_letter_spacing: tracking_em * size, ..Default::default() },
    );
    painter.layout_job(job)
}

/// Paints text so that the `anchor` point of its box sits at `pos`.
pub fn text(
    painter: &Painter,
    pos: Pos2,
    anchor: Align2,
    s: impl Into<String>,
    font: FontId,
    color: Color32,
) -> Rect {
    text_sp(painter, pos, anchor, s, font, color, 0.0)
}

/// Like [`text`], with letter spacing in ems.
pub fn text_sp(
    painter: &Painter,
    pos: Pos2,
    anchor: Align2,
    s: impl Into<String>,
    font: FontId,
    color: Color32,
    tracking_em: f32,
) -> Rect {
    let g = galley(painter, s, font, color, tracking_em);
    let rect = anchor.anchor_size(pos, g.size());
    painter.galley(rect.min, g, color);
    rect
}

/// Horizontal alignment for [`css_text`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CssAlign {
    /// The text starts at the box's left edge.
    Left,
    /// The text is centred in the box.
    Center,
}

/// Places one line of text the way a browser lays out a CSS text box from `x0` to `x1`, with a line
/// box `line_h` tall from `top`. The font's row is centred in the line box. Letter spacing also
/// follows the last glyph, so centred text sits half a space left of centre. Returns the glyph
/// rectangle, snapped to physical pixels.
#[allow(clippy::too_many_arguments)] // together they describe one text box
pub fn css_text(
    painter: &Painter,
    x0: f32,
    x1: f32,
    top: f32,
    align: CssAlign,
    s: &str,
    font: FontId,
    line_h: f32,
    ls_em: f32,
    color: Color32,
    shadow: Option<(Vec2, Color32)>,
) -> Rect {
    let ls = ls_em * font.size;
    let g = galley(painter, s.to_owned(), font, color, ls_em);
    let w = g.size().x + ls;
    let x = match align {
        CssAlign::Left => x0,
        CssAlign::Center => (x0 + x1) / 2.0 - w / 2.0,
    };
    let y = top + (line_h - g.size().y) / 2.0;
    let at = pos2(crate::paint::snap(painter, x), crate::paint::snap(painter, y));
    if let Some((off, sc)) = shadow {
        painter.galley_with_override_text_color(at + off, g.clone(), sc);
    }
    let rect = Rect::from_min_size(at, g.size());
    painter.galley(at, g, color);
    rect
}

/// Width of `s` without painting it.
pub fn text_width(painter: &Painter, s: &str, font: FontId, tracking_em: f32) -> f32 {
    galley(painter, s.to_owned(), font, Color32::WHITE, tracking_em).size().x
}

/// Shortens `s` with an ellipsis until it fits in `max_w`.
pub fn ellipsize(painter: &Painter, s: &str, font: FontId, max_w: f32) -> String {
    if text_width(painter, s, font.clone(), 0.0) <= max_w {
        return s.to_owned();
    }
    let chars: Vec<char> = s.chars().collect();
    let mut n = chars.len();
    while n > 0 {
        n -= 1;
        let cand: String = chars[..n].iter().collect::<String>() + "…";
        if text_width(painter, &cand, font.clone(), 0.0) <= max_w {
            return cand;
        }
    }
    "…".to_owned()
}

/// Rich text for egui widgets that take `WidgetText`.
pub fn rt(s: impl Into<String>, font: FontId, color: Color32) -> egui::RichText {
    egui::RichText::new(s).font(font).color(color)
}

/// Gear text below this size in physical pixels is not drawn.
const MIN_TEXT_PX: f32 = 3.5;

/// Whether text of `size` points comes out large enough to draw on this display.
pub fn legible(painter: &Painter, size: f32) -> bool {
    size * painter.pixels_per_point() >= MIN_TEXT_PX
}
