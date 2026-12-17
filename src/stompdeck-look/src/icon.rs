// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — stroke icons and SVG path parsing
// Copyright (C) 2026 Micca Dev
//
// Draws the app's line icons at any size and colour. The icons are compiled in from
// assets/icons/icons.json as SVG path data on a 24-unit grid, and the gear drawings use the same
// path parser.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Line icons, and a small SVG path parser that flattens curves and arcs into polylines.

use std::collections::HashMap;
use std::f32::consts::PI;
use std::sync::{Mutex, OnceLock};

use egui::epaint::{PathShape, PathStroke};
use egui::{Color32, Painter, Pos2, Rect, StrokeKind, pos2, vec2};

const ICONS_JSON: &str = include_str!("../../../assets/icons/icons.json");

/// Flattened subpaths, each with its points and whether it is closed.
type Polylines = Vec<(Vec<Pos2>, bool)>;

fn icons() -> &'static HashMap<String, Polylines> {
    static M: OnceLock<HashMap<String, Polylines>> = OnceLock::new();
    M.get_or_init(|| {
        let v: serde_json::Value = serde_json::from_str(ICONS_JSON).expect("icons.json is not valid");
        v.get("icons")
            .and_then(|m| m.as_object())
            .map(|m| m.iter().filter_map(|(k, d)| Some((k.clone(), parse_path(d.as_str()?)))).collect())
            .unwrap_or_default()
    })
}

/// Draws the icon `name` centred in `rect`, scaled to its shorter side, with lines `stroke` points
/// wide. At 24 points the icons look right with a 1.6-point line.
pub fn paint(painter: &Painter, name: &str, rect: Rect, color: Color32, stroke: f32) {
    let Some(lines) = icons().get(name) else {
        // Draw a small square for an unknown name, so the gap is easy to spot.
        painter.rect_stroke(rect.shrink(rect.width() * 0.3), 1.0, (1.0, color), StrokeKind::Inside);
        return;
    };
    paint_lines(painter, lines, rect, color, stroke);
}

/// Draws path data `d` on the 24-unit icon grid, like [`paint`]. Use it for one-off glyphs that are
/// not in the icon set. Each path is parsed once.
pub fn paint_path(painter: &Painter, d: &'static str, rect: Rect, color: Color32, stroke: f32) {
    static PATHS: OnceLock<Mutex<HashMap<&'static str, Polylines>>> = OnceLock::new();
    let mut paths = PATHS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    let lines = paths.entry(d).or_insert_with(|| parse_path(d));
    paint_lines(painter, lines, rect, color, stroke);
}

fn paint_lines(painter: &Painter, lines: &Polylines, rect: Rect, color: Color32, stroke: f32) {
    let s = rect.width().min(rect.height()) / 24.0;
    let origin = rect.center() - vec2(12.0, 12.0) * s;
    for (pts, closed) in lines {
        let pts: Vec<Pos2> = pts.iter().map(|p| origin + p.to_vec2() * s).collect();
        if pts.len() < 2 {
            continue;
        }
        if *closed {
            painter.add(PathShape::closed_line(pts, PathStroke::new(stroke, color)));
        } else {
            let (first, last) = (pts[0], pts[pts.len() - 1]);
            painter.add(PathShape::line(pts, PathStroke::new(stroke, color)));
            // Round caps.
            painter.circle_filled(first, stroke / 2.0, color);
            painter.circle_filled(last, stroke / 2.0, color);
        }
    }
}

// ---------------------------------------------------------------------------
// Path parsing
// ---------------------------------------------------------------------------

struct Tok<'a> {
    s: &'a [u8],
    i: usize,
}

impl Tok<'_> {
    fn skip_sep(&mut self) {
        while self.i < self.s.len()
            && (self.s[self.i] == b' ' || self.s[self.i] == b',' || self.s[self.i] == b'\n')
        {
            self.i += 1;
        }
    }
    fn peek_cmd(&mut self) -> Option<u8> {
        self.skip_sep();
        let c = *self.s.get(self.i)?;
        c.is_ascii_alphabetic().then_some(c)
    }
    fn has_number(&mut self) -> bool {
        self.skip_sep();
        self.s.get(self.i).is_some_and(|c| c.is_ascii_digit() || *c == b'-' || *c == b'.' || *c == b'+')
    }
    fn num(&mut self) -> f32 {
        self.skip_sep();
        let start = self.i;
        let mut seen_dot = false;
        let mut seen_e = false;
        if self.i < self.s.len() && (self.s[self.i] == b'-' || self.s[self.i] == b'+') {
            self.i += 1;
        }
        while self.i < self.s.len() {
            let c = self.s[self.i];
            if c.is_ascii_digit() {
                self.i += 1;
            } else if c == b'.' && !seen_dot && !seen_e {
                seen_dot = true;
                self.i += 1;
            } else if (c == b'e' || c == b'E') && !seen_e {
                seen_e = true;
                self.i += 1;
                if self.i < self.s.len() && (self.s[self.i] == b'-' || self.s[self.i] == b'+') {
                    self.i += 1;
                }
            } else {
                break;
            }
        }
        std::str::from_utf8(&self.s[start..self.i]).ok().and_then(|t| t.parse().ok()).unwrap_or(0.0)
    }
    fn point(&mut self) -> Pos2 {
        let x = self.num();
        pos2(x, self.num())
    }
    /// Reads one arc flag. Flags may be written without separators, as in `0 01`.
    fn flag(&mut self) -> bool {
        self.skip_sep();
        let c = self.s.get(self.i).copied().unwrap_or(b'0');
        self.i += 1;
        c == b'1'
    }
}

/// Parses SVG path data into polylines in the path's own coordinates. Supports M, L, H, V, C, S,
/// Q, T, A and Z, both absolute and relative.
pub fn parse_path(d: &str) -> Polylines {
    let mut t = Tok { s: d.as_bytes(), i: 0 };
    let mut p = Pen::default();
    let mut cmd = b'M';
    loop {
        if let Some(c) = t.peek_cmd() {
            cmd = c;
            t.i += 1;
        } else if !t.has_number() {
            break;
        }
        let rel = cmd.is_ascii_lowercase();
        let base = if rel { p.pos.to_vec2() } else { vec2(0.0, 0.0) };
        match cmd.to_ascii_uppercase() {
            b'M' => {
                p.move_to(t.point() + base);
                // Subsequent pairs are implicit L.
                cmd = if rel { b'l' } else { b'L' };
            }
            b'L' => p.line_to(t.point() + base),
            b'H' => {
                let x = t.num();
                p.line_to(pos2(if rel { p.pos.x + x } else { x }, p.pos.y));
            }
            b'V' => {
                let y = t.num();
                p.line_to(pos2(p.pos.x, if rel { p.pos.y + y } else { y }));
            }
            b'C' => {
                let c1 = t.point() + base;
                p.cubic_to(c1, t.point() + base, t.point() + base);
            }
            b'S' => {
                let c1 = p.last_ctrl.map_or(p.pos, |c| p.pos + (p.pos - c));
                p.cubic_to(c1, t.point() + base, t.point() + base);
            }
            b'Q' | b'T' => {
                let q = if cmd.eq_ignore_ascii_case(&b'Q') {
                    t.point() + base
                } else {
                    p.last_quad.map_or(p.pos, |c| p.pos + (p.pos - c))
                };
                p.quad_to(q, t.point() + base);
            }
            b'A' => p.arc(&mut t, base),
            b'Z' => {
                p.close();
                // Z takes no numbers, so a command must follow.
                if t.peek_cmd().is_none() {
                    break;
                }
            }
            _ => break,
        }
    }
    p.flush(false);
    p.out
}

/// Parser state carried from one path command to the next.
#[derive(Default)]
struct Pen {
    out: Polylines,
    cur: Vec<Pos2>,
    pos: Pos2,
    /// Start of the current subpath, where `Z` returns to.
    start: Pos2,
    /// The last cubic's second control point, for `S`.
    last_ctrl: Option<Pos2>,
    /// The last quadratic's control point, for `T`.
    last_quad: Option<Pos2>,
}

impl Pen {
    /// Ends the current subpath. A lone point is dropped.
    fn flush(&mut self, closed: bool) {
        if self.cur.len() >= 2 {
            self.out.push((std::mem::take(&mut self.cur), closed));
        } else {
            self.cur.clear();
        }
    }

    fn move_to(&mut self, at: Pos2) {
        self.flush(false);
        self.pos = at;
        self.start = at;
        self.cur.push(at);
        self.last_ctrl = None;
    }

    fn line_to(&mut self, at: Pos2) {
        self.pos = at;
        self.cur.push(at);
        self.last_ctrl = None;
    }

    fn cubic_to(&mut self, c1: Pos2, c2: Pos2, end: Pos2) {
        cubic(&mut self.cur, self.pos, c1, c2, end);
        self.last_ctrl = Some(c2);
        self.pos = end;
    }

    /// A quadratic Bézier, drawn as the equivalent cubic.
    fn quad_to(&mut self, q: Pos2, end: Pos2) {
        let pos = self.pos;
        cubic(&mut self.cur, pos, pos + (q - pos) * (2.0 / 3.0), end + (q - end) * (2.0 / 3.0), end);
        self.last_quad = Some(q);
        self.last_ctrl = None;
        self.pos = end;
    }

    /// Reads the arc command's arguments from `t` and draws the arc.
    fn arc(&mut self, t: &mut Tok, base: egui::Vec2) {
        let rx = t.num();
        let ry = t.num();
        let rot = t.num();
        let large = t.flag();
        let sweep = t.flag();
        let end = t.point() + base;
        arc_to(&mut self.cur, self.pos, rx, ry, rot, large, sweep, end);
        self.pos = end;
        self.last_ctrl = None;
    }

    fn close(&mut self) {
        if self.cur.len() >= 2 {
            self.flush(true);
        }
        self.pos = self.start;
        self.cur.push(self.pos);
        self.last_ctrl = None;
    }
}

/// Cubic Bézier from `p0` to `p3`, flattened into 12 segments.
fn cubic(cur: &mut Vec<Pos2>, p0: Pos2, p1: Pos2, p2: Pos2, p3: Pos2) {
    if cur.is_empty() {
        cur.push(p0);
    }
    let n = 12;
    for i in 1..=n {
        let t = i as f32 / n as f32;
        let u = 1.0 - t;
        let p = p0.to_vec2() * (u * u * u)
            + p1.to_vec2() * (3.0 * u * u * t)
            + p2.to_vec2() * (3.0 * u * t * t)
            + p3.to_vec2() * (t * t * t);
        cur.push(p.to_pos2());
    }
}

/// Flattens an SVG elliptical arc by converting its endpoint form to centre form.
#[allow(clippy::too_many_arguments)] // the SVG arc command's own parameters
fn arc_to(cur: &mut Vec<Pos2>, p0: Pos2, rx: f32, ry: f32, rot_deg: f32, large: bool, sweep: bool, p1: Pos2) {
    if cur.is_empty() {
        cur.push(p0);
    }
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx < 1e-4 || ry < 1e-4 || p0 == p1 {
        cur.push(p1);
        return;
    }
    let phi = rot_deg.to_radians();
    let (sp, cp) = phi.sin_cos();
    let dx = (p0.x - p1.x) / 2.0;
    let dy = (p0.y - p1.y) / 2.0;
    let x1 = cp * dx + sp * dy;
    let y1 = -sp * dx + cp * dy;
    let lam = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
    if lam > 1.0 {
        let s = lam.sqrt();
        rx *= s;
        ry *= s;
    }
    let num = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let mut co = (num / den).max(0.0).sqrt();
    if large == sweep {
        co = -co;
    }
    let cxp = co * rx * y1 / ry;
    let cyp = -co * ry * x1 / rx;
    let cx = cp * cxp - sp * cyp + (p0.x + p1.x) / 2.0;
    let cy = sp * cxp + cp * cyp + (p0.y + p1.y) / 2.0;
    let ang = |ux: f32, uy: f32, vx: f32, vy: f32| (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
    let t1 = ang(1.0, 0.0, (x1 - cxp) / rx, (y1 - cyp) / ry);
    let mut dt = ang((x1 - cxp) / rx, (y1 - cyp) / ry, (-x1 - cxp) / rx, (-y1 - cyp) / ry);
    if !sweep && dt > 0.0 {
        dt -= 2.0 * PI;
    } else if sweep && dt < 0.0 {
        dt += 2.0 * PI;
    }
    let n = ((dt.abs() / (PI / 12.0)).ceil() as usize).max(2);
    for i in 1..=n {
        let t = t1 + dt * i as f32 / n as f32;
        let (st, ct) = t.sin_cos();
        let x = cx + rx * ct * cp - ry * st * sp;
        let y = cy + rx * ct * sp + ry * st * cp;
        cur.push(pos2(x, y));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_icons_parse() {
        let json: serde_json::Value = serde_json::from_str(ICONS_JSON).unwrap();
        let listed = json["icons"].as_object().expect("an icons object").len();
        assert!(listed > 0, "icons.json lists icons");
        assert_eq!(icons().len(), listed, "every icon loaded");
        for (k, v) in icons() {
            assert!(!v.is_empty(), "{k} has no strokes");
            for (pts, _) in v {
                for p in pts {
                    assert!(p.x > -1.0 && p.x < 25.0 && p.y > -1.0 && p.y < 25.0, "{k} out of grid: {p:?}");
                }
            }
        }
    }

    #[test]
    fn arc_reaches_endpoint() {
        let v = parse_path("M4 17a8 8 0 0 1 16 0");
        let last = *v[0].0.last().unwrap();
        assert!((last.x - 20.0).abs() < 0.01 && (last.y - 17.0).abs() < 0.01);
    }
}
