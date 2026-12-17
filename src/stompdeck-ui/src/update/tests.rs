// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — update check tests
// Copyright (C) 2026 Micca Dev
//
// Tests of the version rules, reply parsing and release notes of the update check. None of them
// touch the network, and a fake fetcher stands in for WinHTTP.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, mpsc};

use super::*;

fn v(s: &str) -> Option<Version> {
    Version::parse(s)
}

fn ver(major: u64, minor: u64, patch: u64) -> Version {
    Version { major, minor, patch }
}

fn repo() -> Repo {
    Repo::from_url("https://github.com/miccadev/stompdeck").unwrap()
}

#[test]
fn versions_parse() {
    assert_eq!(v("0.0.2"), Some(ver(0, 0, 2)));
    assert_eq!(v("v0.0.2"), Some(ver(0, 0, 2)));
    assert_eq!(v("V1.20.3"), Some(ver(1, 20, 3)));
    assert_eq!(v(" v2.0.0 "), Some(ver(2, 0, 0)));
    assert_eq!(v("1.2.3+build.7"), Some(ver(1, 2, 3)), "build metadata is ignored");
    for bad in [
        "",
        "v",
        "1",
        "1.2",
        "1.2.3.4",
        "1.2.x",
        "a.b.c",
        "v1..3",
        "1.2.3-beta.1",
        "1.2.3-rc+b",
        "nightly",
        "-1.2.3",
        "1.2.3 x",
        "vv1.2.3",
    ] {
        assert_eq!(v(bad), None, "{bad:?}");
    }
    assert_eq!(Version::current().to_string(), env!("CARGO_PKG_VERSION"));
}

#[test]
fn only_a_higher_version_is_an_update() {
    let cur = ver(0, 0, 1);
    let r = repo();
    let check = |tag: &str| parse_latest(&reply(tag), cur, &r).unwrap();
    assert!(matches!(check("v0.0.2"), Outcome::Available(rel) if rel.version == ver(0, 0, 2)));
    assert!(matches!(check("0.1.0"), Outcome::Available(_)), "no v prefix");
    assert!(matches!(check("v1.0.0"), Outcome::Available(_)));
    for same_or_lower in ["v0.0.1", "0.0.1", "v0.0.0"] {
        assert!(matches!(check(same_or_lower), Outcome::UpToDate { newest: Some(_), .. }), "{same_or_lower}");
    }
    for no_update in ["v0.0.2-beta.1", "nightly", "release-7", ""] {
        assert_eq!(
            check(no_update),
            Outcome::UpToDate { tag: no_update.into(), newest: None },
            "{no_update}: pre-release or unreadable tag = no update"
        );
    }
    // Compared as numbers, not text.
    assert!(ver(0, 10, 0) > ver(0, 9, 9) && ver(1, 0, 0) > ver(0, 99, 99));
}

fn reply(tag: &str) -> Vec<u8> {
    serde_json::json!({
        "tag_name": tag,
        "html_url": format!("https://github.com/miccadev/stompdeck/releases/tag/{tag}"),
        "published_at": "2027-01-12T09:30:00Z",
        "body": "## Changes\r\n* EQ frequency knobs show **Hz** and kHz\r\n* See [the notes](https://example.com/x)\r\n",
        "assets": [{"browser_download_url": "https://example.com/setup.exe"}],
    })
    .to_string()
    .into_bytes()
}

#[test]
fn release_fields() {
    let Outcome::Available(rel) = parse_latest(&reply("v0.0.2"), ver(0, 0, 1), &repo()).unwrap() else {
        panic!("newer");
    };
    assert_eq!(rel.url, "https://github.com/miccadev/stompdeck/releases/tag/v0.0.2");
    assert_eq!(rel.released.as_deref(), Some("12 Jan 2027"));
    assert_eq!(rel.notes, "Changes\n- EQ frequency knobs show Hz and kHz\n- See the notes");
    // Optional fields may be missing, but a missing tag or bad JSON is an error.
    let bare = br#"{"tag_name":"v9.0.0"}"#;
    let Outcome::Available(rel) = parse_latest(bare, ver(0, 0, 1), &repo()).unwrap() else { panic!() };
    assert_eq!(rel.url, "https://github.com/miccadev/stompdeck/releases/tag/v9.0.0");
    assert_eq!((rel.released, rel.notes.as_str()), (None, ""));
    assert!(parse_latest(br#"{"name":"x"}"#, ver(0, 0, 1), &repo()).is_err());
    assert!(parse_latest(b"<html>rate limited</html>", ver(0, 0, 1), &repo()).is_err());
}

#[test]
fn release_page_url_is_checked() {
    let r = repo();
    let ok = "https://github.com/miccadev/stompdeck/releases/tag/v0.0.2";
    assert_eq!(release_page(Some(ok), "v0.0.2", &r), ok);
    let built = "https://github.com/miccadev/stompdeck/releases/tag/v0.0.2";
    for bad in [
        None,
        Some("https://evil.example/miccadev/stompdeck/releases/tag/v0.0.2"),
        Some("http://github.com/miccadev/stompdeck/releases/tag/v0.0.2"),
        Some("https://github.com/other/stompdeck/releases/tag/v0.0.2"),
        Some("https://github.com/miccadev/stompdeck-fork/releases/tag/v0.0.2"),
        Some("https://github.com/miccadev/stompdeck/releases/"),
        Some("https://github.com/miccadev/stompdeck/releases/../../../evil"),
        Some("https://github.com/miccadev/stompdeck/releases/tag/v0.0.2\" onclick=x"),
        Some("https://github.com/miccadev/stompdeck/releases/tag/v1 x"),
        Some("javascript:alert(1)"),
        Some("https://github.com.evil.example/miccadev/stompdeck/releases/tag/v0.0.2"),
    ] {
        assert_eq!(release_page(bad, "v0.0.2", &r), built, "{bad:?}");
    }
    // A tag with odd characters is encoded into one path segment.
    assert_eq!(
        release_page(None, "v1.0.0/../x y", &r),
        "https://github.com/miccadev/stompdeck/releases/tag/v1.0.0%2F..%2Fx%20y"
    );
}

#[test]
fn repository_and_endpoint() {
    let r = repo();
    assert_eq!((r.owner.as_str(), r.name.as_str()), ("miccadev", "stompdeck"));
    assert_eq!(r.api_latest(), "https://api.github.com/repos/miccadev/stompdeck/releases/latest");
    assert_eq!(
        Repo::from_url("https://github.com/a/b.git/"),
        Some(Repo { owner: "a".into(), name: "b".into() })
    );
    for bad in
        ["https://gitlab.com/a/b", "https://github.com/a", "https://github.com/a/b/c", "github.com/a/b"]
    {
        assert_eq!(Repo::from_url(bad), None, "{bad}");
    }
    // The workspace's repository URL is the one the About window links to, and the app as built
    // asks that repository's releases.
    assert_eq!(crate::REPO_URL, "https://github.com/miccadev/stompdeck");
    assert_eq!(Repo::from_url(crate::REPO_URL).as_ref(), Some(&r));
    let built = endpoint(crate::REPO_IS_PLACEHOLDER, Repo::from_url(crate::REPO_URL).as_ref(), None);
    assert_eq!(built.as_deref(), Some("https://api.github.com/repos/miccadev/stompdeck/releases/latest"));
    // A placeholder gets no endpoint and a published repository the API. A debug override wins.
    assert_eq!(endpoint(true, Some(&r), None), None);
    assert_eq!(endpoint(false, Some(&r), None).as_deref(), Some(r.api_latest().as_str()));
    assert_eq!(endpoint(false, None, None), None);
    let local = "http://127.0.0.1:8765/latest".to_owned();
    assert_eq!(endpoint(true, Some(&r), Some(local.clone())), Some(local));
}

#[test]
fn urls_split() {
    let u = split_url("https://api.github.com/repos/a/b/releases/latest").unwrap();
    assert_eq!(
        u,
        UrlParts { secure: true, host: "api.github.com", port: 443, path: "/repos/a/b/releases/latest" }
    );
    let u = split_url("http://127.0.0.1:8765/latest").unwrap();
    assert_eq!((u.secure, u.host, u.port, u.path), (false, "127.0.0.1", 8765, "/latest"));
    assert_eq!(split_url("https://example.com").unwrap().path, "/");
    assert!(split_url("http://example.com/latest").is_err(), "plain http only for this computer");
    assert!(split_url("ftp://example.com/").is_err());
    assert!(split_url("https://user@example.com/").is_err());
    assert!(split_url("https://:443/").is_err());
    assert!(split_url("https://example.com:99999/").is_err());
}

#[test]
fn markdown_becomes_plain_text() {
    let md = "# Stompdeck 0.0.2\r\n\r\n\r\n## What's new\n* **EQ** knobs show *Hz* and kHz\n+ The app runs from __any__ folder\n- Fixes in `preset list` scrolling\n  - nested ~~old~~ item\n\n> Quoted note\n\n---\n\nSee [the release notes](https://example.com/notes) and ![logo](logo.png).\nAuto link <https://example.com/x>, a <b>tag</b> and <!-- hidden --> text.\n```\ncode block line\n```\n[ref]: https://example.com/ref\nKeep snake_case_names and 3 < 4 > 2.\n1. Numbered\n";
    let want = "Stompdeck 0.0.2\n\nWhat's new\n- EQ knobs show Hz and kHz\n- The app runs from any folder\n- Fixes in preset list scrolling\n  - nested old item\n\nQuoted note\n\nSee the release notes and logo.\nAuto link https://example.com/x, a tag and  text.\ncode block line\nKeep snake_case_names and 3 < 4 > 2.\n1. Numbered";
    assert_eq!(markdown_to_text(md), want);
    assert_eq!(markdown_to_text(""), "");
    assert_eq!(markdown_to_text("\n\n  \n"), "");
}

#[test]
fn notes_are_cut_at_4_kb() {
    let long = "é".repeat(3000); // 6000 bytes, 2 bytes per char
    let notes = release_notes(&long);
    assert!(notes.ends_with("\n\u{2026}"));
    let kept = notes.trim_end_matches("\n\u{2026}");
    assert_eq!(kept.len(), NOTES_MAX, "cut at a char boundary within the first 4 KB");
    assert_eq!(release_notes("short"), "short");
    assert_eq!(release_notes(&"a".repeat(NOTES_MAX)), "a".repeat(NOTES_MAX), "exactly 4 KB is not cut");
}

#[test]
fn release_dates() {
    assert_eq!(release_date("2027-01-12T09:30:00Z").as_deref(), Some("12 Jan 2027"));
    assert_eq!(release_date("2026-12-01T00:00:00Z").as_deref(), Some("1 Dec 2026"));
    for bad in ["", "2027-13-01T00:00:00Z", "2027-00-01", "27-01-12", "2027-01-32", "yesterday"] {
        assert_eq!(release_date(bad), None, "{bad}");
    }
}

#[test]
fn start_default_precedence() {
    let on = r#"{"check_updates_at_start": true}"#;
    let off = r#"{"check_updates_at_start": false}"#;
    // The user's own choice in Settings wins.
    assert!(!check_at_start(Some(false), Some(on)));
    assert!(check_at_start(Some(true), Some(off)));
    // Else the installer's choice.
    assert!(!check_at_start(None, Some(off)));
    assert!(check_at_start(None, Some(on)));
    // Otherwise on, as for a build from source or an unreadable file.
    assert!(check_at_start(None, None));
    for junk in ["", "{", "[]", r#"{"check_updates_at_start": "no"}"#, r#"{"other": false}"#] {
        assert!(check_at_start(None, Some(junk)), "{junk:?}");
    }
}

#[test]
fn reply_size_limit() {
    let mut body = Vec::new();
    append_limited(&mut body, &[1; 600], 1000).unwrap();
    append_limited(&mut body, &[2; 400], 1000).unwrap();
    assert_eq!(body.len(), 1000, "exactly the limit is fine");
    assert!(append_limited(&mut body, &[3], 1000).is_err());
    assert_eq!(MAX_REPLY, 1024 * 1024);
    assert!(
        append_limited(&mut Vec::new(), &vec![0; MAX_REPLY + 1], MAX_REPLY).unwrap_err().contains("1 MB")
    );
}

// ---------------------------------------------------------------- the check, with a fake fetcher

/// URL, User-Agent, headers, timeout and size limit of one request.
type Seen = (String, String, Vec<(String, String)>, Duration, usize);

/// Records each request and answers with `reply`, after `hold` is released if one is set.
struct Fake {
    reply: Result<Vec<u8>, String>,
    /// If set, the answer waits until this channel gets a message or its sender is dropped.
    hold: Mutex<Option<mpsc::Receiver<()>>>,
    /// The answer has been returned.
    done: AtomicBool,
    calls: AtomicUsize,
    seen: Mutex<Vec<Seen>>,
}

impl Fake {
    fn new(reply: Result<Vec<u8>, String>) -> Arc<Self> {
        Arc::new(Self {
            reply,
            hold: Mutex::new(None),
            done: AtomicBool::new(false),
            calls: AtomicUsize::new(0),
            seen: Mutex::new(Vec::new()),
        })
    }
}

impl Fetch for Fake {
    fn get(
        &self,
        url: &str,
        user_agent: &str,
        headers: &[(&str, &str)],
        timeout: Duration,
        limit: usize,
    ) -> Result<Vec<u8>, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let h = headers.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        self.seen.lock().unwrap().push((url.to_owned(), user_agent.to_owned(), h, timeout, limit));
        if let Some(rx) = self.hold.lock().unwrap().take() {
            let _ = rx.recv();
        }
        self.done.store(true, Ordering::SeqCst);
        self.reply.clone()
    }
}

const NOON: LocalTime = LocalTime { year: 2026, month: 12, day: 15, hour: 12, minute: 0 };

fn published(fake: Arc<Fake>) -> Updates {
    let r = repo();
    Updates::new(endpoint(false, Some(&r), None), Some(r), fake)
}

/// Polls until the running check finishes, and fails after 10 seconds.
fn finish(u: &mut Updates) -> Finished {
    let t = Instant::now();
    loop {
        if let Some(f) = u.poll(|| NOON) {
            return f;
        }
        assert!(t.elapsed() < Duration::from_secs(10), "the check did not finish");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn placeholder_makes_no_request() {
    let fake = Fake::new(Ok(reply("v9.9.9")));
    let r = repo();
    let mut u = Updates::new(endpoint(true, Some(&r), None), Some(r), fake.clone());
    assert!(!u.available() && !u.can_check());
    assert!(!u.start(false, None), "no start-up check");
    assert!(!u.start(true, None), "Check now does nothing");
    assert_eq!(u.poll(|| NOON), None);
    assert_eq!(fake.calls.load(Ordering::SeqCst), 0, "no request at all");
    assert_eq!(status_line(&u, NOON), StatusLine::Plain(NOT_PUBLISHED.into()));
}

#[test]
fn a_check_sends_only_the_fixed_request() {
    let fake = Fake::new(Ok(reply("v0.0.2")));
    let mut u = published(fake.clone());
    assert_eq!(
        status_line(&u, NOON),
        StatusLine::Plain(format!("You have version {} \u{b7} not checked yet", Version::current()))
    );
    assert!(u.start(true, None));
    assert!(u.checking() && !u.can_check());
    assert!(!u.start(true, None), "one check at a time");
    assert_eq!(status_line(&u, NOON), StatusLine::Plain("Checking GitHub\u{2026}".into()));
    let f = finish(&mut u);
    assert!(f.manual && matches!(f.result, Ok(Outcome::Available(_))));
    assert_eq!(fake.calls.load(Ordering::SeqCst), 1);
    let seen = fake.seen.lock().unwrap();
    let (url, agent, headers, timeout, limit) = &seen[0];
    assert_eq!(url, "https://api.github.com/repos/miccadev/stompdeck/releases/latest");
    assert_eq!(agent, &format!("Stompdeck-Editor/{}", env!("CARGO_PKG_VERSION")));
    assert_eq!(
        headers,
        &vec![
            ("Accept".to_owned(), "application/vnd.github+json".to_owned()),
            ("X-GitHub-Api-Version".to_owned(), "2022-11-28".to_owned()),
        ]
    );
    assert_eq!((*timeout, *limit), (Duration::from_secs(10), 1024 * 1024));
    assert_eq!(
        status_line(&u, NOON),
        StatusLine::Available { version: "0.0.2".into(), current: Version::current().to_string() }
    );
    let (dir, line) = log_line(&f);
    assert!(
        dir == Dir::Info
            && line.contains("version 0.0.2 is available")
            && line.ends_with("/releases/tag/v0.0.2")
    );
}

#[test]
fn up_to_date_keeps_the_time() {
    let mut u = published(Fake::new(Ok(reply(&format!("v{}", Version::current())))));
    u.start(true, None);
    let f = finish(&mut u);
    assert!(matches!(f.result, Ok(Outcome::UpToDate { newest: Some(_), .. })));
    assert_eq!(u.status, Status::UpToDate { at: NOON });
    assert_eq!(
        status_line(&u, NOON),
        StatusLine::Plain(format!(
            "You have the latest version ({}) \u{b7} checked today 12:00",
            Version::current()
        ))
    );
    assert_eq!(u.pill_version(None), None, "no pill when up to date");
}

#[test]
fn skipped_version_hides_only_the_pill() {
    let mut u = published(Fake::new(Ok(reply("v0.0.2"))));
    u.start(false, None);
    finish(&mut u);
    assert_eq!(u.pill_version(None), Some(ver(0, 0, 2)));
    assert_eq!(u.pill_version(Some("0.0.2")), None, "skipped");
    assert_eq!(u.pill_version(Some("v0.0.2")), None, "same version written with a v");
    assert_eq!(u.pill_version(Some("0.0.1")), Some(ver(0, 0, 2)), "a higher release than the skipped one");
    assert_eq!(u.pill_version(Some("garbage")), Some(ver(0, 0, 2)));
    // Settings still shows it as available.
    assert!(matches!(status_line(&u, NOON), StatusLine::Available { .. }));
}

#[test]
fn errors_at_start_are_silent_after_check_now_amber() {
    for (reply, want) in [
        (Err("HTTP 403".to_owned()), REFUSED),
        (Ok(b"not json".to_vec()), UNREADABLE),
        (Ok(br#"{"name":"x"}"#.to_vec()), UNREADABLE),
    ] {
        // At start a failure only goes to the log, and the status stays "not checked".
        let mut u = published(Fake::new(reply.clone()));
        u.start(false, None);
        let f = finish(&mut u);
        assert!(f.result.is_err());
        assert_eq!(u.status, Status::NotChecked);
        let (dir, line) = log_line(&f);
        assert!(dir == Dir::Warn && line.starts_with("update check at start failed: "), "{line}");
        // A manual check shows the amber line.
        let mut u = published(Fake::new(reply));
        u.start(true, None);
        finish(&mut u);
        assert_eq!(u.status, Status::Failed);
        assert_eq!(status_line(&u, NOON), StatusLine::Warn(want.into()));
        assert!(u.can_check(), "Check now can be pressed again; never a retry by itself");
    }
}

/// After a failed manual check the status line names the cause.
#[test]
fn check_now_failures_name_their_cause() {
    for (reply, line) in [
        (Err("connect: could not connect".to_owned()), COULD_NOT_REACH),
        (Err("timed out".to_owned()), COULD_NOT_REACH),
        (Err("HTTP 404".to_owned()), NO_RELEASE),
        (Err("HTTP 403".to_owned()), REFUSED),
        (Err("HTTP 429".to_owned()), REFUSED),
        (Err("HTTP 500".to_owned()), REFUSED),
        (Ok(b"<html>".to_vec()), UNREADABLE),
    ] {
        let mut u = published(Fake::new(reply.clone()));
        u.start(true, None);
        finish(&mut u);
        assert_eq!(u.status, Status::Failed, "{reply:?}");
        assert_eq!(status_line(&u, NOON), StatusLine::Warn(line.into()), "{reply:?}");
    }
    assert_eq!(
        (http_status("HTTP 404"), http_status("HTTP x"), http_status("timed out")),
        (Some(404), None, None)
    );
}

#[test]
fn a_check_that_hangs_times_out() {
    // The reply is held back until the check has timed out.
    let (release, hold): (Sender<()>, _) = channel();
    let fake = Fake::new(Ok(reply("v0.0.2")));
    *fake.hold.lock().unwrap() = Some(hold);
    let mut u = published(fake.clone());
    u.deadline = Duration::from_millis(30);
    u.start(true, None);
    let f = finish(&mut u);
    assert_eq!(f.result, Err("timed out".into()));
    assert_eq!(u.status, Status::Failed);
    // The late reply is dropped.
    drop(release);
    let t = Instant::now();
    while !fake.done.load(Ordering::SeqCst) {
        assert!(t.elapsed() < Duration::from_secs(10), "the fake did not answer");
        std::thread::yield_now();
    }
    assert_eq!(u.poll(|| NOON), None);
    assert_eq!(u.status, Status::Failed);
    assert!(Updates::new(None, None, Arc::new(NoNetwork)).deadline > TIMEOUT);
}

#[test]
fn log_lines() {
    let up = Finished {
        manual: true,
        result: Ok(Outcome::UpToDate { tag: "v0.0.1".into(), newest: Some(ver(0, 0, 1)) }),
    };
    assert_eq!(log_line(&up), (Dir::Info, "update check: up to date (latest release v0.0.1)".into()));
    let odd =
        Finished { manual: false, result: Ok(Outcome::UpToDate { tag: "nightly".into(), newest: None }) };
    assert!(log_line(&odd).1.contains("\"nightly\" is not a plain version"));
}
