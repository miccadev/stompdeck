// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — fixed colours outside the theme palette
// Copyright (C) 2026 Micca Dev
//
// A few fixed colours that several panels share but the theme palette does not hold, such as
// light text on dark buttons and the ring of secondary buttons.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use eframe::egui::Color32;

/// Light text on dark buttons and rows.
pub const LIGHT_TEXT: Color32 = Color32::from_rgb(0xE6, 0xE9, 0xEE);
/// Ring of secondary buttons and dashed placeholders, also used for the scrollbar thumb.
pub const SECONDARY_RING: Color32 = Color32::from_rgb(0x3A, 0x3F, 0x4C);
/// A bright cyan for highlights.
pub const SIGNAL_CYAN: Color32 = Color32::from_rgb(0x3F, 0xD8, 0xFF);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::hex;

    /// The constants are exactly the colours they name.
    #[test]
    fn shared_colours_match_their_hex() {
        assert_eq!(LIGHT_TEXT, hex("#E6E9EE"));
        assert_eq!(SECONDARY_RING, hex("#3A3F4C"));
        assert_eq!(SIGNAL_CYAN, hex("#3FD8FF"));
    }
}
