// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — style tables for the gear drawings
// Copyright (C) 2026 Micca Dev
//
// The backgrounds, box shadows, colours, SVG paths and sizes of the pedal, amp head, cabinet and
// knob drawings, with the styles written as CSS strings. The painters in `gear` and
// `widgets::knob` look them up and `css` draws them.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! A test checks that every string stays within the CSS subset that `css` understands.

// ---------------------------------------------------------------------------
// Shared
// ---------------------------------------------------------------------------

/// Chrome corner protector on amp heads and cabinets.
pub const CORNER_BG: &str = "linear-gradient(135deg, #f2f4f6, #8d939c 55%, #50555e)";
/// Shadow of a chrome corner protector.
pub const CORNER_SHADOW: &str = "0 1px 2px rgba(0,0,0,.6)";

// ---------------------------------------------------------------------------
// Cabinet
// ---------------------------------------------------------------------------

/// Cabinet frame finishes.
pub const CAB_FINISH: &[(&str, &str)] = &[
    ("black", "repeating-linear-gradient(45deg,#141416 0 2px,#1d1d21 2px 4px)"),
    ("tweed", "repeating-linear-gradient(45deg,#cfac70 0 3px,#a8854d 3px 5px)"),
    ("cream", "linear-gradient(180deg,#f1e7cf,#d3c09a)"),
    (
        "wood",
        "repeating-linear-gradient(90deg, rgba(60,30,10,.2) 0 2px, rgba(0,0,0,0) 2px 9px), linear-gradient(90deg,#7b4d24,#a8743a 50%,#7b4d24)",
    ),
    ("mesh", "linear-gradient(180deg,#25272c,#121317)"),
    ("graphite", "linear-gradient(180deg,#2a2d35,#15171c)"),
];

/// Grille cloths.
pub const CAB_GRILLE: &[(&str, &str)] = &[
    (
        "basket",
        "repeating-linear-gradient(45deg,#26272b 0 3px,#151619 3px 6px), repeating-linear-gradient(-45deg,rgba(255,255,255,.04) 0 3px,rgba(0,0,0,0) 3px 6px)",
    ),
    (
        "wheat",
        "repeating-linear-gradient(0deg,#cdbb8f 0 2px,#b19e72 2px 4px), repeating-linear-gradient(90deg,rgba(0,0,0,.08) 0 2px,rgba(0,0,0,0) 2px 4px)",
    ),
    (
        "sparkle",
        "radial-gradient(circle, rgba(255,255,255,.55) .7px, rgba(0,0,0,0) 1.2px) 0 0 / 5px 5px, linear-gradient(180deg,#8f959e,#6b717a)",
    ),
    ("oxblood", "repeating-linear-gradient(45deg,#5b2a2a 0 2px,#3f1a1c 2px 4px)"),
    ("mesh", "radial-gradient(circle, #050506 1.4px, #3a3d44 1.9px) 0 0 / 6px 6px"),
    (
        "salt",
        "radial-gradient(circle, rgba(255,255,255,.5) .6px, rgba(0,0,0,0) 1px) 0 0 / 4px 4px, radial-gradient(circle, rgba(0,0,0,.4) .6px, rgba(0,0,0,0) 1px) 2px 2px / 4px 4px, #6d6a63",
    ),
    (
        "diamond",
        "repeating-linear-gradient(60deg,rgba(0,0,0,.35) 0 1.5px,rgba(0,0,0,0) 1.5px 9px), repeating-linear-gradient(-60deg,rgba(0,0,0,.35) 0 1.5px,rgba(0,0,0,0) 1.5px 9px), linear-gradient(180deg,#4a3a2e,#2e241c)",
    ),
];

/// Default piping colour for each frame finish.
pub const CAB_PIPE: &[(&str, &str)] = &[
    ("black", "#C9CCD2"),
    ("tweed", "#3B2412"),
    ("cream", "#3A2518"),
    ("wood", "#F1E6CF"),
    ("mesh", "#FF6A2B"),
    ("graphite", "#5C6270"),
];

/// Centre and radius of each speaker for every configuration, relative to the grille.
pub const CAB_SPEAKERS: &[(&str, &[[f32; 3]])] = &[
    ("1x8", &[[74.0, 74.0, 40.0]]),
    ("1x12", &[[74.0, 74.0, 56.0]]),
    ("2x12", &[[38.0, 74.0, 29.0], [110.0, 74.0, 29.0]]),
    ("2x15", &[[37.0, 74.0, 31.0], [111.0, 74.0, 31.0]]),
    ("4x10", &[[42.0, 42.0, 24.0], [106.0, 42.0, 24.0], [42.0, 106.0, 24.0], [106.0, 106.0, 24.0]]),
    ("4x12", &[[40.0, 40.0, 27.0], [108.0, 40.0, 27.0], [40.0, 108.0, 27.0], [108.0, 108.0, 27.0]]),
];

/// Cabinet frame shadows. `{pipe}` stands for the piping colour, which gets the hex alpha `44`.
pub const CAB_FRAME_SHADOW: &str = "inset 0 0 0 1px rgba(0,0,0,.4), inset 0 2px 0 rgba(255,255,255,.18), inset 0 0 0 5px {pipe}44, 0 18px 26px -10px rgba(0,0,0,.75)";
/// Inner rim and top shading of the grille cloth.
pub const CAB_GRILLE_SHADOW: &str = "inset 0 0 0 2px rgba(0,0,0,.35), inset 0 6px 12px rgba(0,0,0,.35)";
/// Speaker cone with its surround rings.
pub const CAB_SPEAKER_BG: &str = "radial-gradient(circle, rgba(0,0,0,0) 0 30%, rgba(0,0,0,.16) 31% 88%, rgba(0,0,0,.34) 89% 93%, rgba(255,255,255,.06) 94% 100%)";
/// Speaker cone shading.
pub const CAB_SPEAKER_SHADOW: &str = "inset 0 0 14px rgba(0,0,0,.35)";
/// Speaker dust cap.
pub const CAB_DUSTCAP_BG: &str =
    "radial-gradient(circle at 40% 35%, rgba(255,255,255,.1), rgba(0,0,0,.25) 70%)";
/// Dust cap rim.
pub const CAB_DUSTCAP_SHADOW: &str = "0 0 0 2px rgba(0,0,0,.24)";
/// Cabinet nameplate.
pub const CAB_PLATE_BG: &str = "linear-gradient(180deg, #e9ecef, #9aa1ab)";
/// Cabinet nameplate shadow.
pub const CAB_PLATE_SHADOW: &str = "0 1px 2px rgba(0,0,0,.5)";
/// Speaker-configuration badge fill.
pub const CAB_BADGE_BG: &str = "rgba(10,11,14,.75)";
/// Speaker-configuration badge text.
pub const CAB_BADGE_INK: &str = "#E6E9EE";
/// Icon of the digital cabinet on a 48-unit grid. The first path is the closed speaker body with
/// butt caps, the second the waves with round caps.
pub const CAB_ICON_DIGI: &[&str] =
    &["M8 18h8l12-9v30l-12-9H8z", "M34 17a10 10 0 0 1 0 14M38 12a16 16 0 0 1 0 24"];
/// Digital speaker icon colour.
pub const CAB_ICON_DIGI_INK: &str = "#FF6A2B";
/// Stroke width of the digital speaker icon, in grid units.
pub const CAB_ICON_DIGI_STROKE: f32 = 2.5;
/// Jack plug icon of the direct cabinet on a 48-unit grid, with round caps and joins. The paths
/// are the lead, the grip lines, the collar, the sleeve and the tip. The body is
/// [`CAB_ICON_DIRECT_RECT`].
pub const CAB_ICON_DIRECT: &[&str] =
    &["M3 24h8", "M16 20v8M20 20v8", "M25 20h4v8h-4", "M29 21.5h8v5h-8z", "M39 21.5h2.5l3.5 2.5-3.5 2.5H39z"];
/// Plug body as an SVG rectangle with x, y, width, height and corner radius.
pub const CAB_ICON_DIRECT_RECT: [f32; 5] = [11.0, 17.0, 14.0, 14.0, 3.0];
/// Jack plug icon colour.
pub const CAB_ICON_DIRECT_INK: &str = "#3FD8FF";
/// Stroke width of the jack plug icon, in grid units.
pub const CAB_ICON_DIRECT_STROKE: f32 = 2.2;

// ---------------------------------------------------------------------------
// Amp head
// ---------------------------------------------------------------------------

/// Amp carrying handle.
pub const AMP_HANDLE_BG: &str = "linear-gradient(180deg, #3a2c24, #17110d)";
/// Amp carrying handle shadow.
pub const AMP_HANDLE_SHADOW: &str = "inset 0 1px 0 rgba(255,255,255,.2), 0 2px 3px rgba(0,0,0,.5)";
/// Handle end caps.
pub const AMP_CAP_BG: &str = "linear-gradient(#e9ecef, #7d838c)";
/// Amp frame shadows. `{pipe}` stands for the piping colour of the era or model.
pub const AMP_FRAME_SHADOW: &str = "inset 0 0 0 3px {pipe}, inset 0 0 0 5px rgba(0,0,0,.35), inset 0 2px 0 5px rgba(255,255,255,.12), 0 20px 30px -10px rgba(0,0,0,.75)";
/// Control plate rim. `{pipe}` stands for the piping colour of the era or model.
pub const AMP_PLATE_SHADOW: &str =
    "inset 0 1px 0 rgba(255,255,255,.35), inset 0 -1px 0 rgba(0,0,0,.4), 0 0 0 2px {pipe}";
/// Power toggle socket.
pub const AMP_TOGGLE_BG: &str = "#0c0d10";
/// Power toggle socket rim.
pub const AMP_TOGGLE_SHADOW: &str = "inset 0 0 0 1px rgba(255,255,255,.12)";
/// Power toggle lever.
pub const AMP_LEVER_BG: &str = "linear-gradient(#f1f2f4, #9aa0a9)";
/// Pilot light, amp on.
pub const AMP_PILOT_ON_BG: &str = "radial-gradient(circle at 40% 35%, #fff3c2, #ff9a2e 55%, #a2360d)";
/// Pilot light glow, amp on.
pub const AMP_PILOT_ON_SHADOW: &str = "0 0 12px #ff8a2b, 0 0 0 3px rgba(0,0,0,.35)";
/// Pilot light, amp off.
pub const AMP_PILOT_OFF_BG: &str = "#3a1d10";
/// Pilot light bezel, amp off.
pub const AMP_PILOT_OFF_SHADOW: &str = "0 0 0 3px rgba(0,0,0,.35)";

/// Typeface, weight and size of the amp's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameFace {
    /// Big Shoulders Display, extra bold, 30 units high.
    Shoulders,
    /// Damion script, 34 units high.
    Damion,
}

/// The look shared by the amp models of one era.
#[derive(Debug, Clone, Copy)]
pub struct Era {
    /// Key used by `era` in amps.json.
    pub key: &'static str,
    /// Frame background.
    pub frame: &'static str,
    /// Piping colour of the frame and plate rims.
    pub pipe: &'static str,
    /// Control-plate background.
    pub plate: &'static str,
    /// Plate label colour.
    pub ink: &'static str,
    /// Name lettering colour.
    pub name: &'static str,
    /// Name lettering weight, size and face.
    pub face: NameFace,
    /// Knob style.
    pub ks: &'static str,
}

/// The amp eras. The first one, `chime`, is the fallback.
pub const AMP_ERAS: &[Era] = &[
    Era {
        key: "chime",
        frame: "repeating-linear-gradient(90deg, rgba(0,0,0,.04) 0 1px, rgba(0,0,0,0) 1px 3px), linear-gradient(180deg,#f1e7cf,#d6c49f)",
        pipe: "#3a2518",
        plate: "linear-gradient(180deg,#6b2533,#41121c)",
        ink: "#F3E5C4",
        name: "#3a2518",
        face: NameFace::Shoulders,
        ks: "chrome",
    },
    Era {
        key: "plexi",
        frame: "repeating-linear-gradient(45deg,#1a1a1e 0 2px,#232328 2px 4px)",
        pipe: "#e9e3d3",
        plate: "linear-gradient(180deg, rgba(255,214,140,.95) 0%, rgba(236,160,58,.92) 45%, rgba(176,104,24,.95) 100%)",
        ink: "#24170A",
        name: "#e9e3d3",
        face: NameFace::Damion,
        ks: "skirt",
    },
    Era {
        key: "tweed",
        frame: "repeating-linear-gradient(45deg,#cfac70 0 3px,#a8854d 3px 5px), repeating-linear-gradient(-45deg,rgba(80,50,20,.3) 0 2px,rgba(0,0,0,0) 2px 5px)",
        pipe: "#3b2412",
        plate: "linear-gradient(180deg,#eef1f4,#9ea5ae)",
        ink: "#1f2126",
        name: "#3b2412",
        face: NameFace::Damion,
        ks: "chicken",
    },
    Era {
        key: "black",
        frame: "repeating-linear-gradient(45deg,#141416 0 2px,#1c1c20 2px 4px)",
        pipe: "#c9ccd2",
        plate: "linear-gradient(180deg,#1d1f24,#0e0f12)",
        ink: "#F2F3F5",
        name: "#F2F3F5",
        face: NameFace::Damion,
        ks: "skirt",
    },
    Era {
        key: "modern",
        frame: "radial-gradient(circle, #474b54 1.3px, #101114 1.8px) 0 0 / 6px 6px",
        pipe: "#FF6A2B",
        plate: "linear-gradient(180deg,#191b20,#08090b)",
        ink: "#E6E9EE",
        name: "#E6E9EE",
        face: NameFace::Shoulders,
        ks: "bold",
    },
    Era {
        key: "house",
        frame: "linear-gradient(180deg,#2a2d35,#15171c)",
        pipe: "#FF6A2B",
        plate: "linear-gradient(180deg,#22252c,#101216)",
        ink: "#E6E9EE",
        name: "#FF8A4C",
        face: NameFace::Shoulders,
        ks: "jewel",
    },
    Era {
        key: "solid",
        frame: "linear-gradient(180deg,#1b1c20,#0e0f11)",
        pipe: "#8d939c",
        plate: "repeating-linear-gradient(90deg,#d1d5da 0 1px,#b9bec5 1px 3px)",
        ink: "#14161a",
        name: "#d1d5da",
        face: NameFace::Shoulders,
        ks: "chrome",
    },
    Era {
        key: "acoustic",
        frame: "repeating-linear-gradient(90deg, rgba(60,30,10,.18) 0 2px, rgba(0,0,0,0) 2px 9px), linear-gradient(90deg,#8a5a2b,#b8833f 50%,#8a5a2b)",
        pipe: "#f1e6cf",
        plate: "linear-gradient(180deg,#f4ecdb,#d9ccb0)",
        ink: "#2b1d10",
        name: "#f6ecd6",
        face: NameFace::Damion,
        ks: "chrome",
    },
    Era {
        key: "direct",
        frame: "linear-gradient(180deg,#30333b,#1a1c21)",
        pipe: "#5c6270",
        plate: "linear-gradient(180deg,#24272e,#16181d)",
        ink: "#C8CDD6",
        name: "#C8CDD6",
        face: NameFace::Shoulders,
        ks: "jewel",
    },
];

/// Finds an era by key. Unknown keys fall back to `chime`.
pub fn amp_era(key: &str) -> &'static Era {
    AMP_ERAS.iter().find(|e| e.key == key).unwrap_or(&AMP_ERAS[0])
}

// ---------------------------------------------------------------------------
// Pedal
// ---------------------------------------------------------------------------

/// Pedal enclosure. `{c1}` and `{c2}` stand for the model's colours.
pub const PEDAL_ENC_BG: &str = "radial-gradient(120% 60% at 30% 0%, rgba(255,255,255,.22), rgba(255,255,255,0) 60%), linear-gradient(180deg,{c1},{c2})";
/// Enclosure bevels and drop shadow.
pub const PEDAL_ENC_SHADOW: &str = "inset 0 1.5px 0 rgba(255,255,255,.4), inset 0 -3px 0 rgba(0,0,0,.35), inset 0 0 0 1px rgba(0,0,0,.25), 0 22px 30px -8px rgba(0,0,0,.7)";

/// Finish overlays drawn over the enclosure.
pub const PEDAL_FINISH: &[(&str, &str)] = &[
    ("gloss", "linear-gradient(180deg, rgba(255,255,255,.10), rgba(255,255,255,0) 30%)"),
    (
        "sparkle",
        "radial-gradient(circle, rgba(255,255,255,.55) .6px, rgba(255,255,255,0) 1.1px) 0 0 / 7px 7px, radial-gradient(circle, rgba(255,255,255,.35) .5px, rgba(255,255,255,0) 1px) 3px 4px / 5px 5px",
    ),
    (
        "hammer",
        "radial-gradient(circle at 30% 30%, rgba(255,255,255,.14), rgba(255,255,255,0) 45%) 0 0 / 14px 14px, radial-gradient(circle at 70% 65%, rgba(0,0,0,.2), rgba(0,0,0,0) 50%) 0 0 / 11px 11px",
    ),
    (
        "brushed",
        "repeating-linear-gradient(90deg, rgba(255,255,255,.035) 0 1px, rgba(0,0,0,.03) 1px 2px), linear-gradient(90deg, rgba(255,255,255,.06), rgba(255,255,255,0) 40%, rgba(255,255,255,.05) 70%, rgba(255,255,255,0))",
    ),
    ("matte", "linear-gradient(rgba(0,0,0,.12), rgba(0,0,0,.12))"),
];

/// Enclosure screw heads.
pub const PEDAL_SCREW_BG: &str = "radial-gradient(circle at 35% 30%, #f1f2f4, #8a9099 60%, #4a4f58)";
/// Screw head shadow.
pub const PEDAL_SCREW_SHADOW: &str = "0 1px 1px rgba(0,0,0,.5)";
/// Input jack on the left side.
pub const PEDAL_JACK_L_BG: &str = "linear-gradient(90deg, #5c616b, #c3c8d0, #6b707a)";
/// Output jack on the right side.
pub const PEDAL_JACK_R_BG: &str = "linear-gradient(90deg, #6b707a, #c3c8d0, #5c616b)";
/// Treadle rubber tread.
pub const PEDAL_TREAD_BG: &str = "repeating-linear-gradient(180deg, #17181c 0 7px, #2a2c32 7px 10px)";
/// Treadle tread shading.
pub const PEDAL_TREAD_SHADOW: &str = "inset 0 2px 6px rgba(0,0,0,.7), 0 1px 0 rgba(255,255,255,.18)";
/// Treadle position gauge track.
pub const PEDAL_GAUGE_BG: &str = "rgba(0,0,0,.45)";
/// Status LED, on.
pub const PEDAL_LED_ON_BG: &str = "#3EF08A";
/// Status LED glow, on.
pub const PEDAL_LED_ON_SHADOW: &str =
    "0 0 0 2px rgba(0,0,0,.4), 0 0 10px #3EF08A, 0 0 22px rgba(62,240,138,.6)";
/// Status LED, off.
pub const PEDAL_LED_OFF_BG: &str = "#173322";
/// Status LED bezel, off.
pub const PEDAL_LED_OFF_SHADOW: &str = "0 0 0 2px rgba(0,0,0,.4), inset 0 1px 2px rgba(0,0,0,.6)";
/// Footswitch nut.
pub const PEDAL_SWITCH_BG: &str = "conic-gradient(from 30deg, #2b2e35, #4b4f58, #22252b, #4b4f58, #2b2e35)";
/// Footswitch nut shadow.
pub const PEDAL_SWITCH_SHADOW: &str = "0 4px 8px rgba(0,0,0,.6), inset 0 0 0 1px rgba(0,0,0,.5)";
/// Footswitch domed cap.
pub const PEDAL_CAP_BG: &str = "radial-gradient(circle at 40% 32%, #ffffff, #c3c8cf 38%, #6e747e 80%)";
/// Footswitch cap highlight.
pub const PEDAL_CAP_SHADOW: &str = "0 1px 0 rgba(255,255,255,.4) inset";

/// SVG path and stroke width of each motif, on a 200 by 64 grid that is stretched to fit.
pub const MOTIFS: &[(&str, &[(&str, f32)])] = &[
    (
        "waves",
        &[
            (
                "M0 32 C 12 6, 25 6, 37 32 S 62 58, 75 32 S 100 6, 112 32 S 137 58, 150 32 S 175 6, 200 32",
                3.0,
            ),
            (
                "M0 32 C 12 18, 25 18, 37 32 S 62 46, 75 32 S 100 18, 112 32 S 137 46, 150 32 S 175 18, 200 32",
                1.5,
            ),
        ],
    ),
    (
        "flame",
        &[(
            "M0 50 L14 14 L26 44 L40 6 L54 46 L68 12 L82 50 L96 4 L110 44 L124 10 L138 48 L152 8 L166 44 L180 14 L200 50",
            3.0,
        )],
    ),
    (
        "halo",
        &[
            ("M60 64 A 40 40 0 0 1 140 64", 3.0),
            ("M38 64 A 62 62 0 0 1 162 64", 2.0),
            ("M16 64 A 84 84 0 0 1 184 64", 1.2),
        ],
    ),
    ("squeeze", &[("M0 6 L80 26 L120 26 L200 6 M0 58 L80 38 L120 38 L200 58 M0 32 L200 32", 3.0)]),
    ("gate", &[("M0 50 L30 50 L30 12 L80 12 L80 50 L110 50 L110 12 L170 12 L170 50 L200 50", 3.0)]),
    ("sweep", &[("M10 58 Q 100 -30 190 58", 3.0), ("M40 58 Q 100 6 160 58", 2.0)]),
    ("eq", &[("M0 40 C 30 40, 40 12, 60 12 S 90 52, 110 52 S 150 20, 170 26 S 190 36, 200 36", 3.0)]),
];

/// Circles of the `repeats` motif, each with its centre, radius and stroke width.
pub const MOTIF_REPEATS: &[[f32; 4]] = &[
    [26.0, 32.0, 24.0, 3.0],
    [74.0, 32.0, 18.0, 2.5],
    [114.0, 32.0, 13.0, 2.0],
    [146.0, 32.0, 9.0, 1.5],
    [170.0, 32.0, 6.0, 1.2],
    [188.0, 32.0, 3.5, 1.0],
];

// ---------------------------------------------------------------------------
// Knob
// ---------------------------------------------------------------------------

/// Background and box shadow of the knob body for each style.
pub const KNOB_BODY: &[(&str, &str, &str)] = &[
    (
        "jewel",
        "radial-gradient(circle at 50% 26%, #434957 0%, #1c1f27 60%, #111318 100%)",
        "inset 0 1px 0 rgba(255,255,255,.22), 0 3px 7px rgba(0,0,0,.65), 0 0 0 1px #08090b",
    ),
    (
        "skirt",
        "radial-gradient(circle at 50% 45%, #2b2d34 0 52%, #0b0c0f 53% 56%, #1d1e23 57% 100%)",
        "inset 0 1px 0 rgba(255,255,255,.14), 0 3px 7px rgba(0,0,0,.65)",
    ),
    (
        "chrome",
        "radial-gradient(circle at 38% 32%, #ffffff 0%, #dde1e6 24%, #9ea5af 52%, rgba(0,0,0,0) 55%), repeating-conic-gradient(#3b3f46 0deg 5deg, #767c87 5deg 10deg)",
        "0 3px 7px rgba(0,0,0,.6)",
    ),
    (
        "chicken",
        "radial-gradient(circle at 40% 30%, #43302a, #150e0b 72%)",
        "0 3px 7px rgba(0,0,0,.6), inset 0 1px 0 rgba(255,255,255,.12)",
    ),
    ("trim", "radial-gradient(circle at 40% 30%, #d3d8df, #7b818b 72%)", "0 2px 4px rgba(0,0,0,.55)"),
    (
        "bold",
        "radial-gradient(circle at 45% 28%, #33363e, #0c0d10 72%)",
        "inset 0 0 0 2px #000, inset 0 2px 0 rgba(255,255,255,.12), 0 3px 7px rgba(0,0,0,.65)",
    ),
];

/// Knob value track on a dark surface.
pub const KNOB_TRACK_DARK: &str = "rgba(255,255,255,.14)";
/// Knob value track on a light surface.
pub const KNOB_TRACK_LIGHT: &str = "rgba(0,0,0,.28)";
/// Skirt knob pointer.
pub const KNOB_SKIRT_PTR: &str = "#f4f4f4";
/// Chrome knob pointer.
pub const KNOB_CHROME_PTR: &str = "#15171b";
/// Trim knob pointer.
pub const KNOB_TRIM_PTR: &str = "#2a2d33";
/// Inlay stripe drawn over the chicken-head blade.
pub const KNOB_CHICKEN_INLAY: &str =
    "linear-gradient(90deg, rgba(0,0,0,0) 44%, #FFF1D6 44% 56%, rgba(0,0,0,0) 56%)";
/// Chicken-head blade body.
pub const KNOB_CHICKEN_BLADE: &str = "linear-gradient(90deg, #3a2820, #9a7a66 50%, #3a2820)";
/// Fill of the controller badge on a knob.
pub const KNOB_BADGE_BG: &str = "#3FD8FF";
/// Text colour of the controller badge on a knob.
pub const KNOB_BADGE_INK: &str = "#06222B";

/// Background and box shadow of a knob style. Unknown styles get the jewel look.
pub fn knob_body(style: &str) -> (&'static str, &'static str) {
    let (_, bg, sh) = KNOB_BODY.iter().find(|(k, _, _)| *k == style).unwrap_or(&KNOB_BODY[0]);
    (bg, sh)
}

/// Looks up `key` in a table of key and value pairs.
pub fn lookup(table: &'static [(&'static str, &'static str)], key: &str) -> Option<&'static str> {
    table.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::{parse_background, parse_box_shadow};

    /// Every background and shadow stays within the CSS subset the painter understands.
    #[test]
    fn tables_parse() {
        let bg = |s: &str| assert!(parse_background(s).is_some(), "background: {s}");
        let sh = |s: &str| assert!(parse_box_shadow(s).is_some_and(|v| !v.is_empty()), "box-shadow: {s}");
        for (_, v) in CAB_FINISH.iter().chain(CAB_GRILLE).chain(PEDAL_FINISH) {
            bg(v);
        }
        for e in AMP_ERAS {
            bg(e.frame);
            bg(e.plate);
        }
        for (_, b, s) in KNOB_BODY {
            bg(b);
            sh(s);
        }
        for s in [
            CORNER_BG,
            CAB_SPEAKER_BG,
            CAB_DUSTCAP_BG,
            CAB_PLATE_BG,
            CAB_BADGE_BG,
            AMP_HANDLE_BG,
            AMP_CAP_BG,
            AMP_TOGGLE_BG,
            AMP_LEVER_BG,
            AMP_PILOT_ON_BG,
            AMP_PILOT_OFF_BG,
            PEDAL_SCREW_BG,
            PEDAL_JACK_L_BG,
            PEDAL_JACK_R_BG,
            PEDAL_TREAD_BG,
            PEDAL_GAUGE_BG,
            PEDAL_LED_ON_BG,
            PEDAL_LED_OFF_BG,
            PEDAL_SWITCH_BG,
            PEDAL_CAP_BG,
            KNOB_CHICKEN_INLAY,
            KNOB_CHICKEN_BLADE,
        ] {
            bg(s);
        }
        bg(&PEDAL_ENC_BG.replace("{c1}", "#6A8AB0").replace("{c2}", "#2C3F57"));
        for s in [
            CORNER_SHADOW,
            CAB_GRILLE_SHADOW,
            CAB_SPEAKER_SHADOW,
            CAB_DUSTCAP_SHADOW,
            CAB_PLATE_SHADOW,
            AMP_HANDLE_SHADOW,
            AMP_TOGGLE_SHADOW,
            AMP_PILOT_ON_SHADOW,
            AMP_PILOT_OFF_SHADOW,
            PEDAL_ENC_SHADOW,
            PEDAL_SCREW_SHADOW,
            PEDAL_TREAD_SHADOW,
            PEDAL_LED_ON_SHADOW,
            PEDAL_LED_OFF_SHADOW,
            PEDAL_SWITCH_SHADOW,
            PEDAL_CAP_SHADOW,
        ] {
            sh(s);
        }
        sh(&CAB_FRAME_SHADOW.replace("{pipe}", "#3A2518"));
        sh(&AMP_FRAME_SHADOW.replace("{pipe}", "#3a2518"));
        sh(&AMP_PLATE_SHADOW.replace("{pipe}", "#3a2518"));
    }

    /// Spot checks of a few lookups.
    #[test]
    fn table_keys() {
        assert_eq!(lookup(CAB_PIPE, "cream"), Some("#3A2518"));
        assert!(lookup(CAB_GRILLE, "basket").unwrap().starts_with("repeating-linear-gradient(45deg,#26272b"));
        assert_eq!(amp_era("modern").pipe, "#FF6A2B");
        assert_eq!(amp_era("nope").key, "chime");
        assert_eq!(
            knob_body("bold").1,
            "inset 0 0 0 2px #000, inset 0 2px 0 rgba(255,255,255,.12), 0 3px 7px rgba(0,0,0,.65)"
        );
        assert_eq!(CAB_SPEAKERS.len(), 6);
    }
}
