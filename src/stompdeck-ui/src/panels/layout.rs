// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — main area geometry
// Copyright (C) 2026 Micca Dev
//
// Works out where everything in the main column goes, from the heights of the amp stage,
// pedalboard and editor down to each pedal slot, the jacks and the cable. Everything here is a
// pure function of the available space, with no drawing.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! The amp stage, the pedalboard and the editor sit in that order from top to bottom. The panels
//! and the tests below use the same functions, so what is tested is what is drawn.
//!
//! Up to a main-column height of 900 points the rows keep their base heights. Above that, the
//! amp stage and the pedalboard each grow by a fifth of the extra height up to their maximum, and
//! the editor gets the rest. Gear scales with its row but text does not.

use eframe::egui::{Pos2, Rect, Vec2, pos2, vec2};

use crate::gear;
use crate::widgets::controls::hscroll;

// --------------------------------------------------------------------- rows

/// Stage row height at base size.
pub const STAGE_H0: f32 = 236.0;
/// Tallest stage row.
pub const STAGE_H_MAX: f32 = 340.0;
/// Pedalboard row height at base size.
pub const BOARD_H0: f32 = 258.0;
/// Tallest pedalboard row.
pub const BOARD_H_MAX: f32 = 360.0;
/// Below this editor height the whole main column scrolls.
pub const EDITOR_MIN: f32 = 250.0;
/// Main-column height up to which the rows keep their base size.
const BASE_H: f32 = 900.0;
/// Share of the height above `BASE_H` that the amp stage and the pedalboard each grow by.
const GROW: f32 = 0.2;

// -------------------------------------------------------------------- stage

const STAGE_HEADER_H: f32 = 42.0;
const STAGE_PAD_X: f32 = 24.0;
const STAGE_PAD_BOTTOM: f32 = 12.0;
/// Width of the amp ON column and of the preset level column. They match, so the gear row is
/// symmetric.
pub const SIDE_COL_W: f32 = 92.0;
/// Gap between the side columns, the amp and the cabinet.
pub const GEAR_GAP: f32 = 28.0;
/// Amp head scale at the base stage height.
pub const AMP_SCALE0: f32 = 0.92;
/// Stage height minus the amp body height, at base size.
const STAGE_NON_GEAR: f32 = 67.0;
const AMP_BODY0: f32 = 169.0;

// --------------------------------------------------------------- pedalboard

/// Pedal scale on the pedalboard at base size.
pub const BOARD_SCALE0: f32 = 0.44;
/// Largest pedal scale on the pedalboard.
pub const BOARD_SCALE_MAX: f32 = 0.62;
/// Distance from the top of the pedalboard to the top of a slot.
pub const SLOT_TOP: f32 = 14.0;
/// Distance from the top of the pedalboard to the pedal art, past the badge row and a gap.
pub const ART_TOP: f32 = SLOT_TOP + 16.0 + 6.0;
/// Height of the pedal side jacks below the pedal top, at scale 1.
pub const JACK_LINE: f32 = 76.0;
/// Pedal height at scale 1.
pub const PEDAL_BASE_H: f32 = 360.0;
/// Distance of the IN and OUT jack centres from the pedalboard edge, and the jack diameter at the
/// base pedal scale.
const JACK_X: f32 = 25.0;
const JACK_D0: f32 = 22.0;
/// Shortest bare stretch of cable between a jack and the chain.
pub const LEG_MIN: f32 = 24.0;
/// Signal cable thickness at the base pedal scale.
pub const CABLE_H0: f32 = 5.0;
/// Thinnest signal cable.
pub const CABLE_H_MIN: f32 = 3.0;
/// Signal cable corner radius at the base pedal scale.
pub const CABLE_R0: f32 = 3.0;
/// Gap between slots and at both ends of the chain, at the base pedal scale.
pub const CONNECTOR0: f32 = 12.0;
/// Slot width of the amp marker at the base pedal scale.
pub const MARKER_W0: f32 = 48.0;
/// Button size of the amp marker at the base pedal scale.
pub const MARKER_BTN0: f32 = 46.0;

// ------------------------------------------------------------------- editor

/// Height of the editor's header row.
pub const EDITOR_HEADER_H: f32 = 46.0;
const EDITOR_PAD_X: f32 = 20.0;
const EDITOR_PAD_BOTTOM: f32 = 14.0;
/// Width of the controller tabs, which take at most 45 % of the editor body.
pub const TABS_W: f32 = 300.0;
/// Gap between the editor's columns.
pub const EDITOR_GAP: f32 = 14.0;
/// Narrowest useful parameter table. The large pedal shrinks, and then hides, before the table
/// gets any narrower.
pub const TABLE_MIN_W: f32 = 360.0;
/// Smallest scale of the editor's large pedal. Below it the pedal is hidden.
pub const PEDAL_S_MIN: f32 = 0.5;
/// Largest scale of the editor's large pedal.
pub const PEDAL_S_MAX: f32 = 1.3;
/// How much shorter the editor pedal is than the editor body.
pub const PEDAL_MARGIN: f32 = 8.0;
const PEDAL_COL_PAD: f32 = 16.0;

/// Rects and gear scales of the three rows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rows {
    /// Amp stage row.
    pub stage: Rect,
    /// Pedalboard row.
    pub board: Rect,
    /// Block editor row, which takes the rest.
    pub editor: Rect,
    /// Amp head scale for the stage height.
    pub amp_scale: f32,
    /// Pedal scale for the pedalboard height.
    pub board_scale: f32,
}

/// Smallest main column that does not scroll.
pub fn min_main_h() -> f32 {
    STAGE_H0 + BOARD_H0 + EDITOR_MIN
}

/// Splits the main column `main` into the three rows.
pub fn rows(main: Rect) -> Rows {
    let extra = (main.height() - BASE_H).max(0.0);
    let stage_h = (STAGE_H0 + GROW * extra).min(STAGE_H_MAX);
    let board_h = (BOARD_H0 + GROW * extra).min(BOARD_H_MAX);
    let stage = Rect::from_min_size(main.min, vec2(main.width(), stage_h));
    let board = Rect::from_min_size(pos2(main.left(), stage.bottom()), vec2(main.width(), board_h));
    let editor = Rect::from_min_max(pos2(main.left(), board.bottom()), main.max);
    Rows {
        stage,
        board,
        editor,
        amp_scale: AMP_SCALE0 * (stage_h - STAGE_NON_GEAR) / AMP_BODY0,
        board_scale: (BOARD_SCALE0 * board_h / BOARD_H0).min(BOARD_SCALE_MAX),
    }
}

// -------------------------------------------------------------------- stage

/// Amp stage under its header row, with the ON column, the centred amp and cabinet, and the level
/// column.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stage {
    /// Amp ON column on the left.
    pub on_col: Rect,
    /// Preset level column on the right.
    pub level_col: Rect,
    /// Area of the amp head drawing, handle included.
    pub amp: Rect,
    /// Area of the cabinet, as tall as the amp body and level with its bottom.
    pub cab: Rect,
    /// Amp head scale, shrunk if the amp and cabinet would not fit.
    pub amp_scale: f32,
    /// Cabinet scale matching the amp.
    pub cab_scale: f32,
}

impl Stage {
    /// The area of the amp and cabinet together.
    #[cfg(test)]
    pub fn group(&self) -> Rect {
        self.amp.union(self.cab)
    }
}

/// Amp stage geometry in the stage row `rect`. `amp_scale` shrinks if the gear would not fit.
pub fn stage(rect: Rect, amp_scale: f32) -> Stage {
    let row = Rect::from_min_max(
        pos2(rect.left() + STAGE_PAD_X, rect.top() + STAGE_HEADER_H),
        pos2(rect.right() - STAGE_PAD_X, rect.bottom() - STAGE_PAD_BOTTOM),
    );
    let on_col = Rect::from_min_size(row.min, vec2(SIDE_COL_W, row.height()));
    let level_col = Rect::from_min_max(pos2(row.right() - SIDE_COL_W, row.top()), row.max);
    // The group is centred between the two equal columns, which puts it on the stage centre. If
    // it would be wider than that space, the amp and cabinet shrink together.
    let area_w = level_col.left() - on_col.right() - 2.0 * GEAR_GAP;
    let per_scale = gear::AMP_BASE.x + gear::AMP_BODY_H; // amp and cabinet width per unit of scale
    let s = amp_scale.min((area_w - GEAR_GAP) / per_scale).max(0.2);
    let cs = gear::cab_scale_for_amp(s);
    let asize = gear::amp_size(s);
    let csize = gear::cab_size(cs);
    let group_w = asize.x + GEAR_GAP + csize.x;
    let left = rect.center().x - group_w / 2.0;
    let amp = Rect::from_min_size(pos2(left, row.center().y - asize.y / 2.0), asize);
    let cab = Rect::from_min_size(pos2(amp.right() + GEAR_GAP, amp.bottom() - csize.y), csize);
    Stage { on_col, level_col, amp, cab, amp_scale: s, cab_scale: cs }
}

// --------------------------------------------------------------- pedalboard

/// What fills a pedalboard slot, a pedal or the amp marker.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SlotShape {
    /// A pedal of this size at scale 1.
    Pedal(Vec2),
    /// The amp position marker.
    Marker,
}

/// Pedalboard geometry for one chain.
#[derive(Clone, Debug, PartialEq)]
pub struct Board {
    /// The pedalboard row.
    pub rect: Rect,
    /// Pedal scale.
    pub scale: f32,
    /// Scale relative to the base pedal scale. The jacks, the marker and the connectors follow it.
    pub k: f32,
    /// Top of the pedal art.
    pub art_top: f32,
    /// Height of the pedal art.
    pub art_h: f32,
    /// Height of the signal line, shared by the pedal side jacks, the cable, the IN and OUT jacks
    /// and the marker.
    pub line_y: f32,
    /// Centre of the IN jack.
    pub jack_in: Pos2,
    /// Centre of the OUT jack.
    pub jack_out: Pos2,
    /// Radius of the IN / OUT jacks.
    pub jack_r: f32,
    /// Viewport of the scrolling chain, over the full pedalboard height.
    pub row: Rect,
    /// Width of a connector between slots and at both ends.
    pub connector: f32,
    /// Chain width, connectors at both ends included.
    pub content: f32,
    /// The clamped scroll offset.
    pub scroll: f32,
    /// Slot columns, each from the slot top to the bottom of its labels.
    pub slots: Vec<Rect>,
    /// Slot positions relative to the chain start, for scrolling one slot per click.
    pub lefts: Vec<f32>,
    /// The signal cable from the edge of the IN jack to the edge of the OUT jack, centred on
    /// `line_y`. It lies behind the slots and under the jacks, and does not scroll.
    pub cable: Rect,
    /// Corner radius of the cable, at most half its height.
    pub cable_r: f32,
    /// Area of the scrollbar, which is always visible.
    pub scrollbar: Rect,
}

impl Board {
    /// The marker button of slot `i`, centred on the signal line.
    #[cfg(test)]
    pub fn marker_btn(&self, i: usize) -> Rect {
        self.marker_btn_at(self.slots[i].center().x)
    }
    /// The marker button centred at `x` on the signal line.
    pub fn marker_btn_at(&self, x: f32) -> Rect {
        Rect::from_center_size(pos2(x, self.line_y), Vec2::splat(MARKER_BTN0 * self.k))
    }
    /// The pedal art rect of a pedal of base size `base` in slot `i`.
    pub fn pedal_rect(&self, i: usize, base: Vec2) -> Rect {
        let size = base * self.scale;
        Rect::from_min_size(pos2(self.slots[i].center().x - size.x / 2.0, self.art_top), size)
    }
    /// Bottom of the pedal art.
    pub fn art_bottom(&self) -> f32 {
        self.art_top + self.art_h
    }
}

/// Width of a pedalboard slot at pedal scale `scale`.
fn slot_w(shape: SlotShape, scale: f32) -> f32 {
    match shape {
        SlotShape::Pedal(base) => base.x * scale,
        SlotShape::Marker => MARKER_W0 * scale / BOARD_SCALE0,
    }
}

/// Pedalboard geometry in the row `rect`. The chain is centred while it fits, otherwise it
/// scrolls by `scroll`, clamped to the content.
pub fn board(rect: Rect, scale: f32, shapes: &[SlotShape], scroll: f32) -> Board {
    let k = scale / BOARD_SCALE0;
    let art_top = rect.top() + ART_TOP;
    let art_h = PEDAL_BASE_H * scale;
    let line_y = art_top + JACK_LINE * scale;
    let jack_r = JACK_D0 * k / 2.0;
    let jack_in = pos2(rect.left() + JACK_X, line_y);
    let jack_out = pos2(rect.right() - JACK_X, line_y);
    let row = Rect::from_min_max(
        pos2(jack_in.x + jack_r + LEG_MIN, rect.top()),
        pos2((jack_out.x - jack_r - LEG_MIN).max(jack_in.x + jack_r + LEG_MIN), rect.bottom()),
    );
    let connector = CONNECTOR0 * k;
    let widths: Vec<f32> = shapes.iter().map(|s| slot_w(*s, scale)).collect();
    let content = widths.iter().sum::<f32>() + connector * (widths.len() + 1) as f32;
    let (off, _, _) = hscroll(content, row.width(), scroll);
    let x0 = if content <= row.width() { row.center().x - content / 2.0 } else { row.left() - off };
    let mut slots = Vec::with_capacity(widths.len());
    let mut lefts = Vec::with_capacity(widths.len());
    let mut x = x0 + connector;
    for w in &widths {
        lefts.push(x - x0);
        slots.push(Rect::from_min_max(pos2(x, rect.top() + SLOT_TOP), pos2(x + w, rect.bottom() - 24.0)));
        x += w + connector;
    }
    let cable_h = (CABLE_H0 * k).max(CABLE_H_MIN);
    let cable = Rect::from_min_max(
        pos2(jack_in.x + jack_r, line_y - cable_h / 2.0),
        pos2(jack_out.x - jack_r, line_y + cable_h / 2.0),
    );
    let cable_r = (CABLE_R0 * k).min(cable_h / 2.0);
    let scrollbar = Rect::from_min_max(
        pos2(rect.left() + 20.0, rect.bottom() - 20.0),
        pos2(rect.right() - 20.0, rect.bottom() - 6.0),
    );
    Board {
        rect,
        scale,
        k,
        art_top,
        art_h,
        line_y,
        jack_in,
        jack_out,
        jack_r,
        row,
        connector,
        content,
        scroll: off,
        slots,
        lefts,
        cable,
        cable_r,
        scrollbar,
    }
}

// ------------------------------------------------------------------- editor

/// Editor geometry, with the header, the body and the parts inside it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Editor {
    /// Header row with the block, its model and the block commands.
    pub header: Rect,
    /// Everything under the header.
    pub body: Rect,
    /// Controller tabs on the right.
    pub tabs: Rect,
    /// Parameter table in the middle.
    pub table: Rect,
    /// Column, art area and scale of the large pedal. `None` for the amp or when there is no room.
    pub pedal: Option<(Rect, Rect, f32)>,
}

/// Editor geometry in the editor row `rect`. `pedal_base` is the selected pedal's size at scale 1,
/// or `None` for the amp.
pub fn editor(rect: Rect, pedal_base: Option<Vec2>) -> Editor {
    let inner = Rect::from_min_max(
        pos2(rect.left() + EDITOR_PAD_X, rect.top()),
        pos2(rect.right() - EDITOR_PAD_X, rect.bottom() - EDITOR_PAD_BOTTOM),
    );
    let header = Rect::from_min_size(inner.min, vec2(inner.width(), EDITOR_HEADER_H));
    let body = Rect::from_min_max(pos2(inner.left(), header.bottom()), inner.max);
    let tabs_w = TABS_W.min(body.width() * 0.45);
    let tabs = Rect::from_min_max(pos2(body.right() - tabs_w, body.top()), body.max);
    let pedal = pedal_base.and_then(|base| {
        // Fill the body height, but shrink if the table would get narrower than its minimum.
        let mut s = ((body.height() - PEDAL_MARGIN) / PEDAL_BASE_H).clamp(PEDAL_S_MIN, PEDAL_S_MAX);
        let max_col = body.width() - tabs_w - 2.0 * EDITOR_GAP - TABLE_MIN_W;
        if base.x * s + PEDAL_COL_PAD > max_col {
            s = (max_col - PEDAL_COL_PAD) / base.x;
        }
        if s < PEDAL_S_MIN {
            return None;
        }
        let col = Rect::from_min_size(body.min, vec2(base.x * s + PEDAL_COL_PAD, body.height()));
        let size = base * s;
        let art = Rect::from_min_size(col.center() - size / 2.0, size);
        Some((col, art, s))
    });
    let left = pedal.map_or(body.left(), |(col, _, _)| col.right() + EDITOR_GAP);
    let table = Rect::from_min_max(pos2(left, body.top()), pos2(tabs.left() - EDITOR_GAP, body.bottom()));
    Editor { header, body, tabs, table, pedal }
}

// --------------------------------------------------------------------- all

/// The whole main column.
#[derive(Clone, Debug, PartialEq)]
pub struct MainLayout {
    /// The three rows.
    pub rows: Rows,
    /// Amp stage geometry.
    pub stage: Stage,
    /// Pedalboard geometry.
    pub board: Board,
    /// Block editor geometry.
    pub editor: Editor,
}

/// Geometry of the whole main column `main` for a chain of `shapes`.
pub fn main_layout(main: Rect, shapes: &[SlotShape], scroll: f32, editor_pedal: Option<Vec2>) -> MainLayout {
    let rows = rows(main);
    MainLayout {
        stage: stage(rows.stage, rows.amp_scale),
        board: board(rows.board, rows.board_scale, shapes, scroll),
        editor: editor(rows.editor, editor_pedal),
        rows,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gear::PedalShape;

    /// Main column of a window of `size` in points, after the title bar, toolbar, collapsed
    /// console and library panels of `app::frame`.
    fn main_column(size: Vec2) -> Rect {
        Rect::from_min_max(pos2(280.0, 48.0 + 40.0), pos2(size.x, size.y - 30.0))
    }

    /// Window sizes in physical pixels, with their pixels per point.
    const WINDOWS: [(f32, f32, f32); 4] =
        [(1440.0, 900.0, 1.0), (1920.0, 1080.0, 1.0), (2560.0, 1440.0, 1.0), (3840.0, 2160.0, 1.5)];

    /// A typical chain of 10 blocks, as most factory presets have.
    fn chain() -> Vec<SlotShape> {
        let std = PedalShape::Std.base();
        let wide = PedalShape::Wide.base();
        let tread = PedalShape::Treadle.base();
        vec![
            SlotShape::Pedal(tread),
            SlotShape::Pedal(std),
            SlotShape::Pedal(std),
            SlotShape::Marker,
            SlotShape::Pedal(std),
            SlotShape::Pedal(wide),
            SlotShape::Pedal(std),
            SlotShape::Pedal(std),
            SlotShape::Pedal(std),
            SlotShape::Pedal(tread),
        ]
    }

    fn short_chain() -> Vec<SlotShape> {
        let std = PedalShape::Std.base();
        vec![SlotShape::Pedal(std), SlotShape::Marker, SlotShape::Pedal(std), SlotShape::Pedal(std)]
    }

    fn each(f: impl Fn(&str, Rect, &MainLayout, &[SlotShape])) {
        for (w, h, ppp) in WINDOWS {
            let main = main_column(vec2(w, h) / ppp);
            for (name, ch) in [("short", short_chain()), ("10", chain())] {
                let l = main_layout(main, &ch, 0.0, Some(PedalShape::Std.base()));
                f(&format!("{w}x{h}@{ppp} chain {name}"), main, &l, &ch);
            }
        }
    }

    #[test]
    fn rows_at_the_base_window_size() {
        let l = main_layout(main_column(vec2(1440.0, 900.0)), &chain(), 0.0, Some(PedalShape::Std.base()));
        assert_eq!(l.rows.stage.height(), 236.0);
        assert_eq!(l.rows.board.height(), 258.0);
        assert_eq!(l.rows.editor.height(), 900.0 - 88.0 - 30.0 - 236.0 - 258.0);
        assert!((l.stage.amp_scale - 0.92).abs() < 1e-4);
        assert!((l.stage.cab_scale - 0.962).abs() < 1e-3);
        assert!((l.board.scale - 0.44).abs() < 1e-6);
        assert!(
            (l.board.line_y - l.rows.board.top() - 69.4).abs() < 0.5,
            "the jack line sits 69 points into the pedalboard row"
        );
        assert!((l.board.jack_in.y - l.board.jack_r - l.rows.board.top() - 58.4).abs() < 0.5, "jack top 58");
        // The cable is inset 36 at each end and 5 thick with its top at 66.5. Its radius of 3 is
        // clamped to 2.5.
        let (b, board) = (&l.board, l.rows.board);
        assert!(
            (b.cable.left() - board.left() - 36.0).abs() < 1e-3
                && (board.right() - b.cable.right() - 36.0).abs() < 1e-3
        );
        assert!((b.cable.height() - 5.0).abs() < 1e-4 && (b.cable_r - 2.5).abs() < 1e-4);
        assert!((b.cable.top() - board.top() - 66.5).abs() < 0.5, "cable top 66.5");
    }

    #[test]
    fn rows_grow_with_the_window_and_stop_at_their_max() {
        let mut prev = 0.0;
        for (w, h, ppp) in WINDOWS {
            let r = rows(main_column(vec2(w, h) / ppp));
            assert!(r.stage.height() >= prev);
            prev = r.stage.height();
            assert!(r.stage.height() <= STAGE_H_MAX && r.board.height() <= BOARD_H_MAX);
            assert!(r.board_scale <= BOARD_SCALE_MAX);
            assert!(r.editor.height() >= EDITOR_MIN, "{w}x{h}: editor {}", r.editor.height());
        }
        let big = rows(Rect::from_min_size(Pos2::ZERO, vec2(2000.0, 3000.0)));
        assert_eq!((big.stage.height(), big.board.height()), (STAGE_H_MAX, BOARD_H_MAX));
    }

    #[test]
    fn amp_and_cab_group_is_centred() {
        each(|name, main, l, _| {
            let g = l.stage.group();
            assert!(
                (g.center().x - main.center().x).abs() <= 1.0,
                "{name}: group {g:?} vs stage centre {}",
                main.center().x
            );
            // It is also on the centre line of the chain, which is centred while it fits.
            let row_c = l.board.row.center().x;
            assert!((g.center().x - row_c).abs() <= 1.0, "{name}: chain centre {row_c}");
            assert_eq!(l.stage.on_col.width(), l.stage.level_col.width());
            assert!(g.left() >= l.stage.on_col.right() + GEAR_GAP - 0.01, "{name}: overlaps the ON column");
            assert!(
                g.right() <= l.stage.level_col.left() - GEAR_GAP + 0.01,
                "{name}: overlaps the level column"
            );
        });
    }

    #[test]
    fn amp_body_and_cabinet_share_height_and_bottom() {
        each(|name, _, l, _| {
            let body_h = gear::AMP_BODY_H * l.stage.amp_scale;
            assert!((l.stage.cab.height() - body_h).abs() < 0.01, "{name}");
            assert!((l.stage.cab.bottom() - l.stage.amp.bottom()).abs() < 0.01, "{name}");
            assert!(
                l.stage.amp.top() >= l.rows.stage.top() + STAGE_HEADER_H - 3.0,
                "{name}: amp under the header"
            );
            assert!(l.stage.amp.bottom() <= l.rows.stage.bottom(), "{name}: amp inside the stage");
        });
    }

    #[test]
    fn cable_jacks_and_marker_sit_on_the_pedal_jack_line() {
        each(|name, _, l, ch| {
            let b = &l.board;
            assert_eq!(b.jack_in.y, b.line_y, "{name}");
            assert_eq!(b.jack_out.y, b.line_y, "{name}");
            for (i, s) in ch.iter().enumerate() {
                match s {
                    SlotShape::Pedal(base) => {
                        let r = b.pedal_rect(i, *base);
                        let jack = r.top() + JACK_LINE / PEDAL_BASE_H * r.height();
                        assert!((jack - b.line_y).abs() < 0.01, "{name}: pedal {i} jack line");
                    }
                    SlotShape::Marker => {
                        assert!((b.marker_btn(i).center().y - b.line_y).abs() < 0.01, "{name}")
                    }
                }
            }
            // The cable is centred on the jack line and runs from the IN jack edge to the OUT jack
            // edge, across the pedalboard rather than the scrolling chain.
            assert!((b.cable.center().y - b.line_y).abs() < 1e-3, "{name}: cable centre");
            assert!(
                (b.cable.left() - (b.jack_in.x + b.jack_r)).abs() < 1e-3,
                "{name}: starts at the IN jack edge"
            );
            assert!(
                (b.cable.right() - (b.jack_out.x - b.jack_r)).abs() < 1e-3,
                "{name}: ends at the OUT jack edge"
            );
            assert!(
                b.cable.left() < b.row.left() - LEG_MIN + 0.01
                    && b.cable.right() > b.row.right() + LEG_MIN - 0.01,
                "{name}: legs"
            );
            // The thickness follows `k` down to a minimum, and the radius is at most half of it.
            assert!((b.cable.height() - (CABLE_H0 * b.k).max(CABLE_H_MIN)).abs() < 1e-3, "{name}: h");
            assert!(b.cable_r <= b.cable.height() / 2.0 + 1e-4, "{name}: r");
        });
        // Scrolling moves the chain, not the cable.
        let main = main_column(vec2(1440.0, 900.0));
        let long: Vec<SlotShape> = chain().into_iter().chain(chain()).collect();
        let (a, z) = (main_layout(main, &long, 0.0, None).board, main_layout(main, &long, 1e6, None).board);
        assert_ne!(a.slots[0], z.slots[0]);
        assert_eq!(a.cable, z.cable);
    }

    #[test]
    fn chain_centred_or_scrolling() {
        each(|name, _, l, _| {
            let b = &l.board;
            if b.content <= b.row.width() {
                let c = (b.slots.first().unwrap().left() - b.connector
                    + b.slots.last().unwrap().right()
                    + b.connector)
                    / 2.0;
                assert!((c - b.row.center().x).abs() < 0.5, "{name}: chain centred");
            } else {
                assert!(
                    b.slots.first().unwrap().left() - b.connector <= b.row.left() + 0.01,
                    "{name}: scrolls from the left"
                );
            }
            for w in b.slots.windows(2) {
                assert!((w[1].left() - w[0].right() - b.connector).abs() < 0.01, "{name}: connector gap");
            }
        });
        // Scrolled to the end, the last connector ends at the viewport edge.
        let main = main_column(vec2(1440.0, 900.0));
        let b = main_layout(main, &chain(), 1e6, None).board;
        if b.content > b.row.width() {
            assert!((b.slots.last().unwrap().right() + b.connector - b.row.right()).abs() < 0.01);
        }
    }

    #[test]
    fn editor_pedal_fills_the_body() {
        each(|name, _, l, _| {
            let e = &l.editor;
            let (col, art, s) = e.pedal.expect("pedal shown");
            assert!(e.body.height() - art.height() >= PEDAL_MARGIN - 0.01, "{name}: margin");
            assert!(art.top() >= e.body.top() && art.bottom() <= e.body.bottom(), "{name}");
            assert!(
                (col.width() - (PedalShape::Std.base().x * s + 16.0)).abs() < 0.01,
                "{name}: column = base_w·s + 16"
            );
            let fill = (e.body.height() - PEDAL_MARGIN) / PEDAL_BASE_H;
            if (PEDAL_S_MIN..=PEDAL_S_MAX).contains(&fill) {
                assert!(
                    (s - fill).abs() < 1e-4 || e.table.width() >= TABLE_MIN_W - 0.01,
                    "{name}: s {s} vs {fill}"
                );
            }
            assert!(e.table.width() >= TABLE_MIN_W - 0.01, "{name}: table {}", e.table.width());
            assert!(
                col.right() + EDITOR_GAP <= e.table.left() + 0.01
                    && e.table.right() + EDITOR_GAP <= e.tabs.left() + 0.01,
                "{name}: overlap"
            );
        });
        // In a 1440 by 900 window the pedal scale is about 0.61.
        let l = main_layout(main_column(vec2(1440.0, 900.0)), &chain(), 0.0, Some(PedalShape::Std.base()));
        assert!((l.editor.pedal.unwrap().2 - 0.611).abs() < 0.01);
        // Without room for the pedal and the narrowest table, the pedal shrinks and then hides.
        let narrow =
            editor(Rect::from_min_size(Pos2::ZERO, vec2(780.0, 300.0)), Some(PedalShape::Wide.base()));
        assert!(narrow.pedal.is_none_or(|(_, _, s)| s >= PEDAL_S_MIN));
        assert!(narrow.table.width() >= TABLE_MIN_W - 0.01 || narrow.pedal.is_none());
    }

    #[test]
    fn rows_do_not_overlap() {
        each(|name, main, l, _| {
            assert_eq!(l.rows.stage.bottom(), l.rows.board.top(), "{name}");
            assert_eq!(l.rows.board.bottom(), l.rows.editor.top(), "{name}");
            assert_eq!(l.rows.editor.bottom(), main.bottom(), "{name}");
            let b = &l.board;
            assert!(b.art_bottom() < b.scrollbar.top(), "{name}: pedals above the scrollbar");
            assert!(
                b.jack_in.x + b.jack_r < b.row.left() && b.jack_out.x - b.jack_r > b.row.right(),
                "{name}: jacks outside the chain"
            );
        });
    }
}
