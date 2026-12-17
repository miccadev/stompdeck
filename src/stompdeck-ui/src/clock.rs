// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — local clock
// Copyright (C) 2026 Micca Dev
//
// The local time to the minute, for dated backup names and the "checked today 14:02" text of the
// update check.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

/// Short month names, January first.
pub const MONTHS: [&str; 12] =
    ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// A local wall-clock minute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    /// Year, e.g. 2026.
    pub year: u16,
    /// Month 1–12.
    pub month: u8,
    /// Day of the month 1–31.
    pub day: u8,
    /// Hour 0–23.
    pub hour: u8,
    /// Minute 0–59.
    pub minute: u8,
}

/// The current local time. Builds for systems other than Windows fall back to UTC.
pub fn local_now() -> LocalTime {
    #[cfg(windows)]
    {
        let t = stompdeck_look::win::local_time();
        LocalTime { year: t.year, month: t.month, day: t.day, hour: t.hour, minute: t.minute }
    }
    #[cfg(not(windows))]
    {
        let secs =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let (year, month, day) = civil_from_days((secs / 86_400) as i64);
        let s = secs % 86_400;
        LocalTime { year, month, day, hour: (s / 3600) as u8, minute: (s / 60 % 60) as u8 }
    }
}

/// Converts days since 1970-01-01 to year, month and day in the proleptic Gregorian calendar.
#[cfg(any(test, not(windows)))]
fn civil_from_days(z: i64) -> (u16, u8, u8) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
    let year = (yoe + era * 400 + i64::from(month <= 2)) as u16;
    (year, month, day)
}

/// "checked today 14:02", or "checked 12 Jan 14:02" on another day.
pub fn checked_text(at: LocalTime, now: LocalTime) -> String {
    let same_day = (at.year, at.month, at.day) == (now.year, now.month, now.day);
    let day = if same_day {
        "today".to_owned()
    } else {
        format!("{} {}", at.day, MONTHS.get(usize::from(at.month).saturating_sub(1)).unwrap_or(&""))
    };
    format!("checked {day} {:02}:{:02}", at.hour, at.minute)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checked_line_and_clock() {
        let at = LocalTime { year: 2026, month: 12, day: 15, hour: 14, minute: 2 };
        assert_eq!(checked_text(at, at), "checked today 14:02");
        let next_day = LocalTime { day: 16, hour: 0, minute: 5, ..at };
        assert_eq!(checked_text(at, next_day), "checked 15 Dec 14:02");
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_802), (2026, 12, 15));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
        let now = local_now();
        assert!(
            (1..=12).contains(&now.month) && (1..=31).contains(&now.day) && now.hour < 24 && now.minute < 60
        );
    }
}
