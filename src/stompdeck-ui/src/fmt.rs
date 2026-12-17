// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — parameter value formatting
// Copyright (C) 2026 Micca Dev
//
// Turns raw parameter values into the text shown on knobs and in the parameter table, and parses
// typed text back to raw values.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! The rules come from the catalogue's `format` field. Every format has an inverse for typed
//! values.

use stompdeck_core::model::{Catalog, ParamDef, ValueFormat, format_hz};

/// Shows `raw * a + b` with `decimals` places and `suffix`.
#[derive(Debug, Clone, PartialEq)]
struct Linear {
    a: f64,
    b: f64,
    decimals: usize,
    suffix: String,
}

#[derive(Debug, Clone, PartialEq)]
enum Format {
    Linear(Linear),
    /// Values below `n` show as numbers and `n` itself as Repeat Hold. The delays use 100.
    RepeatHold(i64),
    /// Pan around a centre value, shown as LEFT, CENTER or RIGHT with the distance from it.
    Pan(i64),
    /// A frequency knob whose raw value indexes a table of frequencies in Hz.
    Frequency(Vec<u32>),
    /// Enums, cabinets and on and off switches, which `Catalog::display_value` formats.
    Catalog,
}

fn format_of(cat: &Catalog, p: &ParamDef) -> Format {
    if p.address == "CABINET" || cat.enum_labels(p).is_some() {
        return Format::Catalog;
    }
    if let Some(table) = p.frequency_table() {
        return Format::Frequency(table.to_vec());
    }
    // With only a partial Hz table the frequency is not known, so show the raw step without a unit.
    let unit = if p.hz_table.is_some() { "" } else { p.units.as_deref().unwrap_or("") };
    let suffix = |unit: &str| if unit.is_empty() { String::new() } else { format!(" {unit}") };
    match &p.format {
        Some(ValueFormat::Linear { scale, offset, decimals, unit, .. }) => {
            Format::Linear(Linear { a: *scale, b: *offset, decimals: *decimals, suffix: suffix(unit) })
        }
        Some(ValueFormat::Hold { hold_at }) => Format::RepeatHold(*hold_at),
        Some(ValueFormat::Pan { center }) => Format::Pan(*center),
        Some(ValueFormat::Cabinet) => Format::Catalog,
        None => Format::Linear(Linear { a: 1.0, b: 0.0, decimals: 0, suffix: suffix(unit) }),
    }
}

/// Display text for a raw value, such as `0.365 s`, `Repeat Hold` or `LEFT 12`.
/// `n` and the noun, plural unless `n` is 1, such as "1 slot" or "3 slots". The plural adds an s.
pub fn count(n: usize, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

pub fn value(cat: &Catalog, p: &ParamDef, raw: i64) -> String {
    match format_of(cat, p) {
        Format::Linear(l) => {
            let x = raw as f64 * l.a + l.b;
            let mut s = format!("{x:.*}", l.decimals);
            if l.b < 0.0 && x > 0.0 && l.suffix != " ms" {
                s.insert(0, '+');
            }
            s + &l.suffix
        }
        Format::RepeatHold(hold) => {
            if raw >= hold {
                "Repeat Hold".into()
            } else {
                raw.to_string()
            }
        }
        Format::Pan(c) => match raw.cmp(&c) {
            std::cmp::Ordering::Less => format!("LEFT {}", c - raw),
            std::cmp::Ordering::Equal => "CENTER".into(),
            std::cmp::Ordering::Greater => format!("RIGHT {}", raw - c),
        },
        Format::Frequency(_) => p.frequency_hz(raw).map_or_else(|| raw.to_string(), format_hz),
        Format::Catalog => cat.display_value(p, raw),
    }
}

/// Parses typed text back to a raw value, clamped to the range. `None` if it cannot be read.
pub fn parse(cat: &Catalog, p: &ParamDef, text: &str) -> Option<i64> {
    let t = text.trim();
    let num = |s: &str| -> Option<f64> {
        let s: String =
            s.chars().filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-' || *c == '+').collect();
        s.parse().ok()
    };
    let raw = match format_of(cat, p) {
        Format::Linear(l) => ((num(t)? - l.b) / l.a).round() as i64,
        Format::RepeatHold(hold) => {
            if t.to_lowercase().contains("hold") {
                hold
            } else {
                num(t)?.round() as i64
            }
        }
        Format::Pan(c) => {
            let up = t.to_uppercase();
            let n = num(t).unwrap_or(0.0).round() as i64;
            if up.starts_with('L') {
                c - n
            } else if up.starts_with('R') {
                c + n
            } else if up.starts_with('C') {
                c
            } else {
                n
            }
        }
        Format::Frequency(table) => {
            // Accept `1.06 kHz`, `1.06k`, `1060 Hz` or `1060` and take the nearest table entry.
            let hz = num(t)? * if t.to_lowercase().contains('k') { 1000.0 } else { 1.0 };
            let nearest = (0..table.len()).min_by(|&a, &b| {
                (f64::from(table[a]) - hz).abs().total_cmp(&(f64::from(table[b]) - hz).abs())
            })?;
            p.raw_min + nearest as i64
        }
        Format::Catalog => {
            if let Some(labels) = cat.enum_labels(p)
                && let Some(i) = labels.iter().position(|l| l.eq_ignore_ascii_case(t))
            {
                p.raw_min + i as i64
            } else {
                num(t)?.round() as i64
            }
        }
    };
    Some(p.clamp(raw))
}

/// Whether a parameter is bipolar. Bipolar knobs get a centre detent and an arc from 12 o'clock.
pub fn is_bipolar(p: &ParamDef) -> bool {
    matches!(p.format, Some(ValueFormat::Linear { bipolar: true, .. } | ValueFormat::Pan { .. }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cat() -> Catalog {
        Catalog::shipped()
    }

    fn param(cat: &Catalog, block: &str, addr: &str) -> ParamDef {
        cat.blocks
            .iter()
            .filter(|b| b.block == block)
            .flat_map(|b| &b.models)
            .flat_map(|m| &m.params)
            .find(|p| p.address == addr)
            .cloned()
            .unwrap_or_else(|| panic!("{block}.{addr}"))
    }

    /// EQ frequency knobs show the table's value in Hz or kHz, and typed values snap to the
    /// nearest entry.
    #[test]
    fn eq_frequencies_show_hz_and_parse_back() {
        let c = cat();
        let low = param(&c, "eq", "LOW FREQ");
        let mid = param(&c, "eq", "MID FREQ");
        let high = param(&c, "eq", "HIGHFREQ");
        assert_eq!((value(&c, &low, 0), value(&c, &low, 37)), ("60 Hz".into(), "500 Hz".into()));
        assert_eq!(value(&c, &mid, 0), "300 Hz");
        assert_eq!(value(&c, &mid, 21), "1 kHz");
        assert_eq!(value(&c, &mid, 22), "1.06 kHz");
        assert_eq!(value(&c, &mid, 45), "4 kHz");
        assert_eq!((value(&c, &high, 0), value(&c, &high, 24)), ("2 kHz".into(), "8 kHz".into()));
        assert_eq!(value(&c, &high, 4), "2.5 kHz");
        for p in [&low, &mid, &high] {
            for raw in p.raw_min..=p.raw_max {
                assert_eq!(parse(&c, p, &value(&c, p, raw)), Some(raw), "{} {raw}", p.address);
            }
        }
        assert_eq!(parse(&c, &mid, "1060"), Some(22));
        assert_eq!(parse(&c, &mid, "1k"), Some(21));
        assert_eq!(parse(&c, &mid, "1.1 kHz"), Some(23), "1100 Hz is nearest to 1.12 kHz");
        assert_eq!(parse(&c, &mid, "5 Hz"), Some(0));
        assert_eq!(parse(&c, &mid, "20k"), Some(45));
        assert!(!is_bipolar(&mid));
    }

    /// The Zone pedal's MID FREQ table covers only part of its range, so the raw step is shown
    /// without a unit.
    #[test]
    fn partial_frequency_table_shows_the_step() {
        let c = cat();
        let zone = param(&c, "distortion", "MID FREQ");
        assert!(zone.hz_table.is_some() && zone.frequency_table().is_none());
        assert_eq!(value(&c, &zone, 57), "57");
        assert_eq!(parse(&c, &zone, "57"), Some(57));
        assert_eq!(c.display_value(&zone, 57), "57");
    }

    #[test]
    fn formats_round_trip() {
        let c = cat();
        let mid = param(&c, "amp", "MID");
        assert_eq!(value(&c, &mid, 45), "5.5");
        assert_eq!(parse(&c, &mid, "5.5"), Some(45));
        assert!(is_bipolar(&mid));
        let rep = param(&c, "delay", "REPEATS");
        assert_eq!(value(&c, &rep, 100), "Repeat Hold");
        assert_eq!(parse(&c, &rep, "hold"), Some(100));
        let en = param(&c, "delay", "ENABLE");
        assert_eq!(parse(&c, &en, "ON"), Some(1));
        assert_eq!(value(&c, &en, 0), "Off");
        let tap = param(&c, "delay", "TAP DIV");
        assert_eq!(value(&c, &tap, 2), "1/8 dotted");
        assert_eq!(parse(&c, &tap, "1/8 DOTTED"), Some(2));
        let bal = param(&c, "mod", "BALANCE");
        assert_eq!(
            (value(&c, &bal, 90), value(&c, &bal, 99), value(&c, &bal, 101)),
            ("LEFT 9".into(), "CENTER".into(), "RIGHT 2".into())
        );
        assert_eq!(parse(&c, &bal, "R 2"), Some(101));
        assert!(is_bipolar(&bal));
        let time = param(&c, "delay", "TIME");
        assert_eq!(value(&c, &time, 340), "0.340 s");
        assert!(!is_bipolar(&time));
    }
}
