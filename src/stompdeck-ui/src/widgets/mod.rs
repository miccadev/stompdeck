// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — reusable widgets
// Copyright (C) 2026 Micca Dev
//
// The hand-painted building blocks every panel draws with. Each widget takes egui's hover, click,
// drag and focus handling and paints its own look in place of egui's stock style.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

pub mod colours;
pub mod controls;
pub mod global_slider;
pub use stompdeck_look::icon;
pub mod knob;
pub mod tooltip;
