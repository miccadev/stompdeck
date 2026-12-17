// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — CSS parser for the gear drawings
// Copyright (C) 2026 Micca Dev
//
// Parses the subset of CSS `background` and `box-shadow` values the app draws, and places
// gradient stops by the CSS rules.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use eframe::egui::{Color32, Vec2, vec2};

use crate::theme::{Tint, parse_color};

// ---------------------------------------------------------------------------
// Model
// ---------------------------------------------------------------------------

/// A length in a gradient stop or size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Len {
    Px(f32),
    Pct(f32),
}

impl Len {
    /// Resolves the length in screen units. `full` is the 100% length, and `s` scales pixels.
    pub(super) fn at(self, full: f32, s: f32) -> f32 {
        match self {
            Len::Px(v) => v * s,
            Len::Pct(p) => p / 100.0 * full,
        }
    }
}

/// One colour stop. A stop with two positions is stored as two stops.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stop {
    pub color: Color32,
    /// Position along the gradient. `None` spreads it evenly between its neighbours.
    pub pos: Option<Len>,
}

/// Size of a radial gradient.
#[derive(Debug, Clone, PartialEq)]
pub enum RadialSize {
    /// `circle`, sized to reach the farthest corner.
    Circle,
    /// An ellipse with explicit radii, written `W% H%`.
    Ellipse(Len, Len),
}

/// One background layer.
#[derive(Debug, Clone, PartialEq)]
pub enum Layer {
    Solid(Color32),
    Linear {
        angle: f32,
        stops: Vec<Stop>,
        repeat: bool,
    },
    Radial {
        size: RadialSize,
        /// Centre as fractions of the box, or of the tile when tiled.
        at: Vec2,
        stops: Vec<Stop>,
        /// Position and size of the tiles in pixels, written `X Y / W H`.
        tile: Option<(Vec2, Vec2)>,
    },
    Conic {
        from: f32,
        stops: Vec<Stop>,
        repeat: bool,
    },
}

/// A parsed `background` value. The first layer is on top.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Background(pub Vec<Layer>);

/// One parsed `box-shadow` entry, in CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxShadow {
    pub inset: bool,
    pub offset: Vec2,
    pub blur: f32,
    /// Grows the shadow's shape, or shrinks it when negative.
    pub spread: f32,
    pub color: Color32,
}

// ---------------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------------

/// Splits `s` at each `sep` outside parentheses and drops empty parts.
pub fn split_top(s: &str, sep: char) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut start) = (0i32, 0usize);
    for (i, ch) in s.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            c if c == sep && depth == 0 => {
                out.push(s[start..i].trim());
                start = i + ch.len_utf8();
            }
            _ => {}
        }
    }
    out.push(s[start..].trim());
    out.retain(|x| !x.is_empty());
    out
}

/// Splits at whitespace but keeps a bracketed group such as `rgba(...)` in one token.
fn tokens(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut start) = (0i32, None::<usize>);
    for (i, ch) in s.char_indices() {
        match ch {
            '(' => {
                depth += 1;
                start.get_or_insert(i);
            }
            ')' => depth -= 1,
            c if c.is_whitespace() && depth == 0 => {
                if let Some(st) = start.take() {
                    out.push(&s[st..i]);
                }
            }
            _ => {
                start.get_or_insert(i);
            }
        }
    }
    if let Some(st) = start {
        out.push(&s[st..]);
    }
    out
}

fn parse_len(t: &str) -> Option<Len> {
    if let Some(v) = t.strip_suffix('%') {
        return v.parse().ok().map(Len::Pct);
    }
    if let Some(v) = t.strip_suffix("px") {
        return v.parse().ok().map(Len::Px);
    }
    if let Some(v) = t.strip_suffix("deg") {
        // Conic stops in degrees become a percentage of a full turn.
        return v.parse::<f32>().ok().map(|d| Len::Pct(d / 3.6));
    }
    // A bare 0 is a length.
    (t.parse::<f32>().ok() == Some(0.0)).then_some(Len::Px(0.0))
}

/// A length that must be in pixels, as tile positions and shadow offsets are.
fn parse_px(t: &str) -> Option<f32> {
    match parse_len(t)? {
        Len::Px(v) => Some(v),
        Len::Pct(_) => None,
    }
}

fn parse_css_color(t: &str) -> Option<Color32> {
    match t {
        "transparent" => Some(Color32::TRANSPARENT),
        _ => parse_color(t),
    }
}

fn parse_stops(parts: &[&str]) -> Option<Vec<Stop>> {
    let mut out = Vec::new();
    for p in parts {
        let t = tokens(p);
        let color = parse_css_color(t.first()?)?;
        let pos: Vec<Len> = t[1..].iter().map(|x| parse_len(x)).collect::<Option<_>>()?;
        match pos.as_slice() {
            [] => out.push(Stop { color, pos: None }),
            [a] => out.push(Stop { color, pos: Some(*a) }),
            [a, b] => {
                out.push(Stop { color, pos: Some(*a) });
                out.push(Stop { color, pos: Some(*b) });
            }
            _ => return None,
        }
    }
    (!out.is_empty()).then_some(out)
}

fn parse_angle(t: &str) -> Option<f32> {
    match t {
        "to bottom" => Some(180.0),
        "to top" => Some(0.0),
        "to right" => Some(90.0),
        "to left" => Some(270.0),
        _ => t.strip_suffix("deg")?.trim().parse().ok(),
    }
}

/// Parses `x% y%` into fractions.
fn parse_at(t: &[&str]) -> Option<Vec2> {
    match t {
        [x, y] => {
            let f = |s: &str| s.strip_suffix('%')?.parse::<f32>().ok().map(|v| v / 100.0);
            Some(vec2(f(x)?, f(y)?))
        }
        _ => None,
    }
}

/// Parses one layer, either a colour or a gradient function with an optional `X Y / W H` tiling.
fn parse_layer(s: &str) -> Option<Layer> {
    let s = s.trim();
    let Some(open) = s.find('(').filter(|_| !s.starts_with("rgba(") && !s.starts_with('#')) else {
        return parse_css_color(s).map(Layer::Solid);
    };
    let name = &s[..open];
    let mut depth = 0;
    let mut close = None;
    for (i, ch) in s[open..].char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(open + i);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    let args = split_top(&s[open + 1..close], ',');
    let rest = s[close + 1..].trim();
    match name {
        "linear-gradient" | "repeating-linear-gradient" => {
            let (angle, stop_parts) = match args.first().and_then(|a| parse_angle(a)) {
                Some(a) => (a, &args[1..]),
                None => (180.0, &args[..]),
            };
            Some(Layer::Linear {
                angle,
                stops: parse_stops(stop_parts)?,
                repeat: name.starts_with("repeating"),
            })
        }
        "radial-gradient" => {
            let head = tokens(args.first()?);
            // The shape argument may hold `at x% y%`. The default is the centre.
            let at = || match head.iter().position(|t| *t == "at") {
                Some(i) => parse_at(&head[i + 1..]),
                None => Some(vec2(0.5, 0.5)),
            };
            let (size, at, stop_parts) = if head.first().is_some_and(|h| *h == "circle") {
                (RadialSize::Circle, at()?, &args[1..])
            } else if head.len() >= 2
                && parse_len(head[0]).is_some()
                && parse_len(head[1]).is_some()
                && !head.iter().any(|t| parse_css_color(t).is_some())
            {
                (RadialSize::Ellipse(parse_len(head[0])?, parse_len(head[1])?), at()?, &args[1..])
            } else {
                (RadialSize::Circle, vec2(0.5, 0.5), &args[..])
            };
            let tile = if rest.is_empty() {
                None
            } else {
                let (pos, size) = rest.split_once('/')?;
                let (p, z) = (tokens(pos), tokens(size));
                Some((
                    vec2(parse_px(p.first()?)?, parse_px(p.get(1)?)?),
                    vec2(parse_px(z.first()?)?, parse_px(z.get(1)?)?),
                ))
            };
            Some(Layer::Radial { size, at, stops: parse_stops(stop_parts)?, tile })
        }
        "conic-gradient" | "repeating-conic-gradient" => {
            let head = tokens(args.first()?);
            let (from, stop_parts) = if head.first() == Some(&"from") {
                (parse_angle(head.get(1)?)?, &args[1..])
            } else {
                (0.0, &args[..])
            };
            Some(Layer::Conic {
                from,
                stops: parse_stops(stop_parts)?,
                repeat: name.starts_with("repeating"),
            })
        }
        _ => None,
    }
}

/// Parses a `background` value, or gives `None` if any part is unsupported.
pub fn parse_background(s: &str) -> Option<Background> {
    split_top(s, ',').iter().map(|l| parse_layer(l)).collect::<Option<Vec<_>>>().map(Background)
}

/// Parses a comma-separated `box-shadow` list. The first shadow is on top.
pub fn parse_box_shadow(s: &str) -> Option<Vec<BoxShadow>> {
    split_top(s, ',')
        .iter()
        .map(|part| {
            let mut t = tokens(part);
            // `inset` may come first or last.
            let inset = t.contains(&"inset");
            t.retain(|x| *x != "inset");
            let color = parse_css_color(t.last()?)?;
            let n: Vec<f32> = t[..t.len() - 1].iter().map(|x| parse_px(x)).collect::<Option<_>>()?;
            let g = |i: usize| n.get(i).copied().unwrap_or(0.0);
            (n.len() >= 2).then(|| BoxShadow {
                inset,
                offset: vec2(g(0), g(1)),
                blur: g(2),
                spread: g(3),
                color,
            })
        })
        .collect()
}

/// Places the stops along the gradient line, where `full` is the 100% length. CSS rules apply. A
/// missing first position is 0 and a missing last one is 100%. Stops without a position are
/// spread evenly, and positions never go backwards.
pub fn resolve_stops(stops: &[Stop], full: f32, s: f32, tint: Tint) -> Vec<(f32, Color32)> {
    let n = stops.len();
    let mut pos: Vec<Option<f32>> = stops.iter().map(|st| st.pos.map(|l| l.at(full, s))).collect();
    if n == 0 {
        return Vec::new();
    }
    pos[0].get_or_insert(0.0);
    if n > 1 {
        pos[n - 1].get_or_insert(full);
    }
    let mut maxp = f32::NEG_INFINITY;
    for p in pos.iter_mut().flatten() {
        *p = p.max(maxp);
        maxp = *p;
    }
    let mut i = 0;
    while i < n {
        if pos[i].is_none() {
            let j = (i..n).find(|&k| pos[k].is_some()).unwrap_or(n - 1);
            let (a, b) = (pos[i - 1].unwrap_or(0.0), pos[j].unwrap_or(full));
            for (k, p) in pos[i..j].iter_mut().enumerate() {
                *p = Some(a + (b - a) * (k + 1) as f32 / (j - i + 1) as f32);
            }
            i = j;
        }
        i += 1;
    }
    stops.iter().zip(pos).map(|(st, p)| (p.unwrap_or(0.0), tint(st.color))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::no_tint;

    #[test]
    fn parses_gear_backgrounds() {
        let b = parse_background("repeating-linear-gradient(45deg,#141416 0 2px,#1d1d21 2px 4px)").unwrap();
        match &b.0[0] {
            Layer::Linear { angle, stops, repeat } => {
                assert_eq!(*angle, 45.0);
                assert!(*repeat);
                assert_eq!(stops.len(), 4);
                assert_eq!(stops[1].pos, Some(Len::Px(2.0)));
            }
            l => panic!("{l:?}"),
        }
        let b = parse_background("radial-gradient(circle, rgba(255,255,255,.55) .6px, rgba(255,255,255,0) 1.1px) 0 0 / 7px 7px, radial-gradient(circle, rgba(255,255,255,.35) .5px, rgba(255,255,255,0) 1px) 3px 4px / 5px 5px").unwrap();
        assert_eq!(b.0.len(), 2);
        match &b.0[1] {
            Layer::Radial { tile: Some((pos, size)), .. } => {
                assert_eq!(*pos, vec2(3.0, 4.0));
                assert_eq!(*size, vec2(5.0, 5.0));
            }
            l => panic!("{l:?}"),
        }
        let b = parse_background("radial-gradient(120% 60% at 30% 0%, rgba(255,255,255,.22), rgba(255,255,255,0) 60%), linear-gradient(180deg,#6A8AB0,#2C3F57)").unwrap();
        assert!(matches!(
            &b.0[0],
            Layer::Radial { size: RadialSize::Ellipse(Len::Pct(120.0), Len::Pct(60.0)), .. }
        ));
        let b = parse_background("conic-gradient(from 30deg, #2b2e35, #4b4f58, #22252b, #4b4f58, #2b2e35)")
            .unwrap();
        assert!(matches!(
            &b.0[0],
            Layer::Conic { from, stops, repeat: false } if *from == 30.0 && stops.len() == 5
        ));
        let b = parse_background("repeating-conic-gradient(#3b3f46 0deg 5deg, #767c87 5deg 10deg)").unwrap();
        assert!(matches!(&b.0[0], Layer::Conic { repeat: true, stops, .. } if stops.len() == 4));
        let b = parse_background("radial-gradient(circle, rgba(0,0,0,0) 0 30%, rgba(0,0,0,.16) 31% 88%, rgba(0,0,0,.34) 89% 93%, rgba(255,255,255,.06) 94% 100%)").unwrap();
        assert!(matches!(&b.0[0], Layer::Radial { stops, tile: None, .. } if stops.len() == 8));
        assert!(parse_background("#6d6a63").is_some());
        assert!(parse_background("linear-gradient(#e9ecef, #7d838c)").is_some());
        assert!(parse_background("url(x.png)").is_none());
    }

    #[test]
    fn parses_box_shadows() {
        let s = parse_box_shadow("inset 0 1.5px 0 rgba(255,255,255,.4), inset 0 -3px 0 rgba(0,0,0,.35), inset 0 0 0 1px rgba(0,0,0,.25), 0 22px 30px -8px rgba(0,0,0,.7)").unwrap();
        assert_eq!(s.len(), 4);
        assert!(s[0].inset && s[0].offset == vec2(0.0, 1.5));
        assert!(!s[3].inset && s[3].blur == 30.0 && s[3].spread == -8.0);
        let s = parse_box_shadow("0 0 0 2px #3A2518").unwrap();
        assert_eq!(s[0].spread, 2.0);
    }

    #[test]
    fn stop_resolution_follows_css() {
        let st = parse_background("linear-gradient(90deg,#7b4d24,#a8743a 50%,#7b4d24)").unwrap();
        let Layer::Linear { stops, .. } = &st.0[0] else { panic!() };
        let r = resolve_stops(stops, 200.0, 1.0, no_tint);
        assert_eq!(r.iter().map(|x| x.0).collect::<Vec<_>>(), vec![0.0, 100.0, 200.0]);
        // Pixel stops scale with s.
        let st = parse_background("repeating-linear-gradient(45deg,#cfac70 0 3px,#a8854d 3px 5px)").unwrap();
        let Layer::Linear { stops, .. } = &st.0[0] else { panic!() };
        let r = resolve_stops(stops, 100.0, 2.0, no_tint);
        assert_eq!(r.iter().map(|x| x.0).collect::<Vec<_>>(), vec![0.0, 6.0, 6.0, 10.0]);
    }
}
