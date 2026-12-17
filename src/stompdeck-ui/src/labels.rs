// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — parameter labels
// Copyright (C) 2026 Micca Dev
//
// Maps the unit's parameter keys to readable labels. The parameter table shows the full label
// and the gear drawings print a short one under each knob.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Short labels have at most 9 characters. Keys missing from the table fall back to the key in
//! sentence case.

/// Device key, full label and short label.
const LABELS: &[(&str, &str, &str)] = &[
    ("AMOUNT", "Amount", "Amount"),
    ("ATTACK", "Attack", "Attack"),
    ("ATTEN", "Attenuation", "Atten"),
    ("BALANCE", "Balance", "Balance"),
    ("BASS", "Bass", "Bass"),
    ("BLEND", "Blend", "Blend"),
    ("BUTT", "Butt", "Butt"),
    ("CABINET", "Cabinet", "Cab"),
    ("CHOVIB", "Chorus / vibrato", "Cho/Vib"),
    ("CLEAN", "Clean", "Clean"),
    ("COLOR", "Color", "Color"),
    ("DECAY", "Decay", "Decay"),
    ("DEPTH", "Depth", "Depth"),
    ("DIST", "Distortion", "Dist"),
    ("DLY LEVL", "Delay level", "Delay Lvl"),
    ("DOPPLER", "Doppler", "Doppler"),
    ("DRIVE", "Drive", "Drive"),
    ("DRY LEVL", "Dry level", "Dry Lvl"),
    ("DUK LEVL", "Ducker level", "Duck Lvl"),
    ("DUKTHRSH", "Ducker threshold", "Duck Thr"),
    ("ECHO", "Echo", "Echo"),
    ("ENABLE", "On / off", "On"),
    ("ENHANCE", "Enhance", "Enhance"),
    ("FACE", "Face", "Face"),
    ("FILTER", "Filter", "Filter"),
    ("FLUTTER", "Flutter", "Flutter"),
    ("FREQ", "Frequency", "Freq"),
    ("FUZZ", "Fuzz", "Fuzz"),
    ("GAIN", "Gain", "Gain"),
    ("GRUNGE", "Grunge", "Grunge"),
    ("GUNK", "Gunk", "Gunk"),
    ("HARMONIC", "Harmony", "Harmony"),
    ("HEAVE", "Heave", "Heave"),
    ("HIGH", "High", "High"),
    ("HIGH BW", "High bandwidth", "High BW"),
    ("HIGHFREQ", "High frequency", "High Frq"),
    ("HIGHLEVL", "High level", "High Lvl"),
    ("HP LP", "High / low pass", "HP/LP"),
    ("INTENSTY", "Intensity", "Intensity"),
    ("KEY", "Key", "Key"),
    ("LEVEL", "Level", "Level"),
    ("LFOSTART", "LFO start", "LFO Start"),
    ("LIVENESS", "Liveness", "Liveness"),
    ("LOOSETIGHT", "Loose / tight", "Loose/Tgt"),
    ("LOUD", "Loudness", "Loud"),
    ("LOW", "Low", "Low"),
    ("LOW BW", "Low bandwidth", "Low BW"),
    ("LOW FREQ", "Low frequency", "Low Frq"),
    ("LOW LEVL", "Low level", "Low Lvl"),
    ("MANUAL", "Manual", "Manual"),
    ("MID", "Mid", "Mid"),
    ("MID BW", "Mid bandwidth", "Mid BW"),
    ("MID FREQ", "Mid frequency", "Mid Frq"),
    ("MID LEVL", "Mid level", "Mid Lvl"),
    ("MIDBOOST", "Mid boost", "Mid Boost"),
    ("MIX", "Mix", "Mix"),
    ("OCTAVE 1", "Octave 1", "Octave 1"),
    ("OCTAVE 2", "Octave 2", "Octave 2"),
    ("OUTPUT", "Output", "Output"),
    ("OVERDRIV", "Overdrive", "Overdrive"),
    ("PEDAL", "Pedal", "Pedal"),
    ("POSITION", "Position", "Position"),
    ("PREDELAY", "Pre-delay", "Pre-dly"),
    ("RANGE", "Range", "Range"),
    ("RATE", "Rate", "Rate"),
    ("RATIO", "Ratio", "Ratio"),
    ("REGEN", "Regeneration", "Regen"),
    ("RELEASE", "Release", "Release"),
    ("REPEATS", "Repeats", "Repeats"),
    ("REVERB", "Reverb", "Reverb"),
    ("RVB LEVL", "Reverb level", "Rvb Lvl"),
    ("SCALE", "Scale", "Scale"),
    ("SENSTVTY", "Sensitivity", "Sens"),
    ("SHIFT", "Shift", "Shift"),
    ("SMEAR", "Smear", "Smear"),
    ("SPEED", "Speed", "Speed"),
    ("SUCK", "Suck", "Suck"),
    ("SUSTAIN", "Sustain", "Sustain"),
    ("TAP DIV", "Tap division", "Tap Div"),
    ("THRESHLD", "Threshold", "Thresh"),
    ("TIME", "Time", "Time"),
    ("TONE", "Tone", "Tone"),
    ("TREBLE", "Treble", "Treble"),
    ("VIBPAN", "Vibrato / pan", "Vib/Pan"),
    ("VOLUME", "Volume", "Volume"),
    ("VOX", "Vox", "Vox"),
    ("WAH LEVL", "Wah level", "Wah Lvl"),
    ("WAVEFORM", "Waveform", "Wave"),
    ("WIDTH", "Width", "Width"),
    ("WOW", "Wow", "Wow"),
    ("X OVER", "Crossover", "X-Over"),
];

fn find(key: &str) -> Option<&'static (&'static str, &'static str, &'static str)> {
    LABELS.iter().find(|(k, _, _)| *k == key)
}

/// The full label for the parameter table, such as "Delay level".
pub fn label(key: &str) -> String {
    find(key).map_or_else(|| sentence(key), |l| l.1.to_owned())
}

/// The short label printed on the gear drawings, such as "Delay Lvl".
pub fn short(key: &str) -> String {
    find(key).map_or_else(|| sentence(key).chars().take(9).collect(), |l| l.2.to_owned())
}

/// Lower-cases the key and capitalises its first letter.
fn sentence(key: &str) -> String {
    let lower = key.to_lowercase();
    let mut c = lower.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_labels_fit() {
        for (k, _, s) in LABELS {
            assert!(s.chars().count() <= 9, "{k}: {s}");
        }
        assert_eq!(label("DLY LEVL"), "Delay level");
        assert_eq!(label("NEWKEY"), "Newkey");
    }
}
