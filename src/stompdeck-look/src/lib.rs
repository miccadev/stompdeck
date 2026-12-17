// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — shared look of the app and the installer
// Copyright (C) 2026 Micca Dev
//
// Colours, fonts, painting helpers, icons and brand artwork, plus the single-instance and Windows
// helpers. Nothing here talks to the unit.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! The look and window helpers shared by Stompdeck Editor and its installer.

pub mod brand;
pub mod icon;
pub mod instance;
pub mod paint;
pub mod startup;
pub mod theme;
#[cfg(windows)]
pub mod win;
