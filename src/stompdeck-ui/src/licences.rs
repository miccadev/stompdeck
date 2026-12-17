// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — licence notices
// Copyright (C) 2026 Micca Dev
//
// Embeds the licence text shown in the About dialog and, in tests, checks that it still
// matches Cargo.lock and that every Rust source file starts with the full licence header.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! The text holds the app notice, the list of third-party fonts and crates, and the full licence
//! texts. It is generated with cargo-about and stamped with a hash of Cargo.lock, so the tests
//! notice when a dependency changes.

/// The app notice followed by THIRD-PARTY-NOTICES.txt.
pub const ABOUT_LICENSES: &str = include_str!("../../../assets/licenses/ABOUT-LICENSES.txt");

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    const REGENERATE: &str = "regenerate the licence files with cargo-about and rebuild";

    /// 64-bit FNV-1a, the hash of Cargo.lock that the generator stamps the notices with.
    fn fnv1a64(data: &[u8]) -> u64 {
        data.iter().fold(0xCBF2_9CE4_8422_2325_u64, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3))
    }

    /// Fails when Cargo.lock has changed since the licence files were generated, or when the
    /// embedded text and the repository file differ.
    #[test]
    fn notices_match_cargo_lock() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let lock: Vec<u8> = std::fs::read(root.join("Cargo.lock"))
            .expect("Cargo.lock")
            .into_iter()
            .filter(|&b| b != b'\r')
            .collect();
        let stamp = format!("from Cargo.lock (fnv1a64 {:016x})", fnv1a64(&lock));
        let notices = std::fs::read_to_string(root.join("THIRD-PARTY-NOTICES.txt"))
            .expect("THIRD-PARTY-NOTICES.txt")
            .replace("\r\n", "\n");
        assert!(
            notices.contains(&stamp),
            "Cargo.lock changed since the licence files were generated: {REGENERATE}"
        );
        let about = ABOUT_LICENSES.replace("\r\n", "\n");
        assert!(
            about.ends_with(&notices),
            "ABOUT-LICENSES.txt is not app notice + THIRD-PARTY-NOTICES.txt: {REGENERATE}"
        );
        let head =
            format!("{} {}\nCopyright (C) 2026 Micca Dev\n", crate::APP_NAME, env!("CARGO_PKG_VERSION"));
        assert!(about.starts_with(&head), "app notice out of date: {REGENERATE}");
    }

    /// Describes what is wrong with a file's licence header, if anything. The header is the SPDX
    /// line, a "Stompdeck Editor — role" line, the copyright line, `//`, two to five lines saying
    /// what the file does, `//`, the three GPL notice lines and a blank line.
    fn header_problem(text: &str) -> Option<String> {
        let lines: Vec<&str> = text.lines().collect();
        let line = |i: usize| lines.get(i).copied().unwrap_or("");
        let fixed = [
            (0, "// SPDX-License-Identifier: GPL-3.0-or-later"),
            (2, "// Copyright (C) 2026 Micca Dev"),
            (3, "//"),
        ];
        for (i, want) in fixed {
            if line(i) != want {
                return Some(format!("line {}: expected {want:?}", i + 1));
            }
        }
        let role = line(1).strip_prefix("// Stompdeck Editor \u{2014} ").unwrap_or("");
        if role.trim().is_empty() {
            return Some("line 2: expected \"// Stompdeck Editor \u{2014} <role>\"".into());
        }
        let Some(blank) = (4..lines.len()).find(|&i| line(i) == "//") else {
            return Some("no \"//\" line after the description".into());
        };
        let described = blank - 4;
        if !(2..=5).contains(&described) {
            return Some(format!("{described} description lines, expected 2 to 5"));
        }
        if (4..blank).any(|i| !line(i).starts_with("// ")) {
            return Some("description lines must start with \"// \"".into());
        }
        let notice = [
            "// This program is free software: you can redistribute it and/or modify it under the terms of",
            "// the GNU General Public License, version 3 or (at your option) any later version.",
            "// See the LICENSE file for details.",
            "",
        ];
        for (k, want) in notice.iter().enumerate() {
            if line(blank + 1 + k) != *want {
                return Some(format!("line {}: expected {want:?}", blank + 2 + k));
            }
        }
        None
    }

    /// Every Rust source of the workspace carries the full licence header.
    #[test]
    fn every_source_file_has_the_licence_header() {
        fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).expect("read_dir").flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    out.push(p);
                }
            }
        }
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut files = Vec::new();
        walk(&src, &mut files);
        assert!(files.len() > 50, "found {} .rs files", files.len());
        let bad: Vec<String> = files
            .iter()
            .filter_map(|f| {
                let text = std::fs::read_to_string(f).unwrap_or_default().replace("\r\n", "\n");
                header_problem(&text).map(|why| format!("{}: {why}", f.display()))
            })
            .collect();
        assert!(bad.is_empty(), "licence header problems:\n{}", bad.join("\n"));
    }

    #[test]
    fn header_check_rejects_a_short_header() {
        let good = "// SPDX-License-Identifier: GPL-3.0-or-later\n// Stompdeck Editor \u{2014} test\n\
                    // Copyright (C) 2026 Micca Dev\n//\n// One.\n// Two.\n//\n\
                    // This program is free software: you can redistribute it and/or modify it under the terms of\n\
                    // the GNU General Public License, version 3 or (at your option) any later version.\n\
                    // See the LICENSE file for details.\n\nfn main() {}\n";
        assert_eq!(header_problem(good), None);
        let one_line = good.replace("// Two.\n", "");
        assert!(header_problem(&one_line).is_some());
        assert!(header_problem("// SPDX-License-Identifier: GPL-3.0-or-later\nfn main() {}\n").is_some());
    }

    /// The app notice, the components and the licence texts all appear, in that order.
    #[test]
    fn licence_text_has_every_part() {
        let t = ABOUT_LICENSES;
        let order = [
            "either version 3 of the License, or",
            "WITHOUT ANY WARRANTY",
            crate::panels::about::TRADEMARK,
            "THIRD-PARTY COMPONENTS",
            "Fonts (SIL Open Font License 1.1)",
            "egui default fonts",
            "Rust crates (",
            "LICENCE TEXTS",
            "GNU GENERAL PUBLIC LICENSE, Version 3",
            "SIL OPEN FONT LICENSE Version 1.1",
            "MIT License\n---",
            "Apache License, Version 2.0, January 2004\n---",
        ];
        let mut at = 0;
        for needle in order {
            let i = t[at..].find(needle).unwrap_or_else(|| panic!("missing or out of order: {needle:?}"));
            at += i + needle.len();
        }
        for font in [
            "Inter ",
            "Space Grotesk ",
            "JetBrains Mono ",
            "Big Shoulders Display ",
            "Damion ",
            "Hack ",
            "Ubuntu Light ",
            "egui-icons ",
        ] {
            assert!(t.contains(&format!("\n{font}")), "font {font:?} not listed");
        }
        for krate in ["\neframe 0.38", "\negui 0.38", "\nserde_json ", "\nwinit "] {
            assert!(t.contains(krate), "crate {krate:?} not listed");
        }
        for own in ["stompdeck-core", "stompdeck-look", "stompdeck-setup", "stompdeck-ui"] {
            assert!(!t.contains(own), "{own}: own crates are not third-party");
        }
        assert!(!t.contains('\r') && !t.contains('\t'), "plain LF text without tabs");
    }
}
