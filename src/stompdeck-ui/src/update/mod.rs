// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — update check
// Copyright (C) 2026 Micca Dev
//
// Asks GitHub whether a newer version of the app has been published. The app only tells the
// user and can open the release page in the browser. It never downloads, installs or runs
// anything, and the check is a single HTTPS request on a background thread.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! The request asks `releases/latest` of the repository in `REPO_URL`, which never returns drafts
//! or pre-releases. It carries three fixed headers and nothing about the user, the unit, the
//! presets or the computer. While `REPO_IS_PLACEHOLDER` is set no request is made at all. A debug
//! build can point the check at a local test server through `STOMPDECK_UPDATE_API`.
//!
//! Every decision is a pure function, and the network sits behind [`Fetch`] so tests never touch
//! it. [`Updates`] runs one check at a time and keeps the result for as long as the app runs.

use std::fmt;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::app::Dir;
pub use crate::clock::{LocalTime, local_now};
use crate::clock::{MONTHS, checked_text};

#[cfg(windows)]
mod winhttp;

/// Time limit for the request. WinHTTP applies it to each phase of the request in turn.
pub const TIMEOUT: Duration = Duration::from_secs(10);
/// Largest reply accepted. A longer one is an error.
pub const MAX_REPLY: usize = 1024 * 1024;
/// At most this many bytes of the release text are shown as notes.
pub const NOTES_MAX: usize = 4096;
/// The start-up check waits until the splash has closed and the app has run this long.
pub const START_DELAY_S: f64 = 3.0;
/// File the installer writes next to the exe with the user's start-up choice.
pub const INSTALL_DEFAULTS: &str = "install-defaults.json";
/// Environment variable that replaces the GitHub API URL, for a local test server. Only debug
/// builds read it.
#[cfg(debug_assertions)]
pub const API_OVERRIDE_ENV: &str = "STOMPDECK_UPDATE_API";
/// Headers of the request besides the User-Agent.
pub const HEADERS: [(&str, &str); 2] =
    [("Accept", "application/vnd.github+json"), ("X-GitHub-Api-Version", "2022-11-28")];

/// `Stompdeck-Editor/<version>`, with nothing else in it.
pub fn user_agent() -> String {
    format!("Stompdeck-Editor/{}", env!("CARGO_PKG_VERSION"))
}

// ---------------------------------------------------------------------------
// Versions
// ---------------------------------------------------------------------------

/// A release version, `MAJOR.MINOR.PATCH`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    /// Incompatible changes.
    pub major: u64,
    /// New features.
    pub minor: u64,
    /// Fixes.
    pub patch: u64,
}

impl Version {
    /// Parses `MAJOR.MINOR.PATCH` with an optional leading `v` and ignores build metadata after a
    /// `+`. Pre-release versions and anything else give `None`.
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        let s = s.strip_prefix(['v', 'V']).unwrap_or(s);
        let core = s.split_once('+').map_or(s, |(c, _)| c);
        let mut parts = core.split('.');
        let mut num = || -> Option<u64> {
            let p = parts.next()?;
            if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            p.parse().ok()
        };
        let v = Version { major: num()?, minor: num()?, patch: num()? };
        parts.next().is_none().then_some(v)
    }

    /// This build's version.
    pub fn current() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).expect("the package version is not MAJOR.MINOR.PATCH")
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

// ---------------------------------------------------------------------------
// Repository and URLs
// ---------------------------------------------------------------------------

/// The GitHub repository the app comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repo {
    /// Account that owns it.
    pub owner: String,
    /// Repository name.
    pub name: String,
}

impl Repo {
    /// Reads `https://github.com/<owner>/<repo>`, with or without a trailing `/` or `.git`.
    pub fn from_url(url: &str) -> Option<Self> {
        let rest = url.trim().strip_prefix("https://github.com/")?;
        let rest = rest.trim_end_matches('/');
        let rest = rest.strip_suffix(".git").unwrap_or(rest);
        let (owner, name) = rest.split_once('/')?;
        let ok = |s: &str| {
            !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        };
        (ok(owner) && ok(name)).then(|| Repo { owner: owner.to_owned(), name: name.to_owned() })
    }

    /// The API address of the newest published release.
    pub fn api_latest(&self) -> String {
        format!("https://api.github.com/repos/{}/{}/releases/latest", self.owner, self.name)
    }

    /// Every release page starts with this.
    pub fn releases_prefix(&self) -> String {
        format!("https://github.com/{}/{}/releases/", self.owner, self.name)
    }
}

/// The page the app may open for a release. The reply's `html_url` is used only if it is a release
/// page of this repository, and otherwise the page is built from the tag. No other link from the
/// reply is ever opened.
pub fn release_page(html_url: Option<&str>, tag: &str, repo: &Repo) -> String {
    let prefix = repo.releases_prefix();
    let safe = |rest: &str| {
        !rest.is_empty()
            && !rest.contains("..")
            && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._~/%+".contains(&b))
    };
    match html_url.and_then(|u| u.strip_prefix(prefix.as_str()).map(|rest| (u, rest))) {
        Some((u, rest)) if safe(rest) => u.to_owned(),
        _ => format!("{prefix}tag/{}", encode_segment(tag)),
    }
}

/// Percent-encodes one URL path segment, leaving only unreserved characters as they are.
fn encode_segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The URL the check asks, or `None` if no request may be made because the repository is still
/// a placeholder or not on GitHub. `debug_override` replaces the GitHub address.
pub fn endpoint(placeholder: bool, repo: Option<&Repo>, debug_override: Option<String>) -> Option<String> {
    if let Some(u) = debug_override {
        return Some(u);
    }
    if placeholder {
        return None;
    }
    repo.map(Repo::api_latest)
}

/// The value of `STOMPDECK_UPDATE_API` in a debug build. A release build always gets `None`.
pub fn debug_override() -> Option<String> {
    #[cfg(debug_assertions)]
    {
        std::env::var(API_OVERRIDE_ENV).ok().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
    }
    #[cfg(not(debug_assertions))]
    {
        None
    }
}

/// Parts of an `http(s)://host[:port]/path` URL. Plain `http` is allowed only for a test server
/// on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrlParts<'a> {
    /// True for `https`.
    pub secure: bool,
    pub host: &'a str,
    /// The URL's port, or the scheme's default.
    pub port: u16,
    /// Path and query, `/` if the URL has none.
    pub path: &'a str,
}

/// Splits `url` into its parts. User names, a missing host and plain `http` to another computer
/// are refused.
pub fn split_url(url: &str) -> Result<UrlParts<'_>, String> {
    let (secure, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(format!("not an http(s) URL: {url}"));
    };
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if authority.contains('@') {
        return Err("user names in URLs are not supported".into());
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if !p.contains(']') => (h, p.parse::<u16>().map_err(|_| format!("bad port in {url}"))?),
        _ => (authority, if secure { 443 } else { 80 }),
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if host.is_empty() || host.bytes().any(|b| b.is_ascii_whitespace()) {
        return Err(format!("no host in {url}"));
    }
    if !secure && !matches!(host, "127.0.0.1" | "localhost" | "::1") {
        return Err("only https is allowed, or http to a test server on this computer".into());
    }
    Ok(UrlParts { secure, host, port, path })
}

// ---------------------------------------------------------------------------
// The reply
// ---------------------------------------------------------------------------

/// A published release newer than this build.
#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: Version,
    /// The release page, checked by [`release_page`].
    pub url: String,
    /// The UTC date of `published_at`, such as "12 Jan 2027".
    pub released: Option<String>,
    /// The first [`NOTES_MAX`] bytes of the release text, with the Markdown marks removed.
    pub notes: String,
}

/// What the newest release means for this build.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// The release is not newer, or its tag is not a plain version.
    UpToDate {
        tag: String,
        newest: Option<Version>,
    },
    Available(Release),
}

/// Reads a `releases/latest` reply. Only `tag_name`, `html_url`, `published_at` and `body` matter.
pub fn parse_latest(reply: &[u8], current: Version, repo: &Repo) -> Result<Outcome, String> {
    let v: Value = serde_json::from_slice(reply).map_err(|e| format!("the reply is not JSON ({e})"))?;
    let tag = v.get("tag_name").and_then(Value::as_str).ok_or("the reply has no tag_name")?.to_owned();
    let newest = Version::parse(&tag);
    let Some(version) = newest.filter(|n| *n > current) else {
        return Ok(Outcome::UpToDate { tag, newest });
    };
    let url = release_page(v.get("html_url").and_then(Value::as_str), &tag, repo);
    let released = v.get("published_at").and_then(Value::as_str).and_then(release_date);
    let body = v.get("body").and_then(Value::as_str).unwrap_or("");
    Ok(Outcome::Available(Release { version, url, released, notes: release_notes(body) }))
}

/// Turns `2027-01-12T09:30:00Z` into "12 Jan 2027".
pub fn release_date(published_at: &str) -> Option<String> {
    let d = published_at.get(..10)?;
    let mut it = d.split('-');
    let (y, m, day) = (it.next()?, it.next()?, it.next()?);
    if y.len() != 4 || m.len() != 2 || day.len() != 2 {
        return None;
    }
    let (y, m, day) = (y.parse::<u32>().ok()?, m.parse::<usize>().ok()?, day.parse::<u32>().ok()?);
    let name = MONTHS.get(m.checked_sub(1)?)?;
    (1..=31).contains(&day).then(|| format!("{day} {name} {y}"))
}

/// The first [`NOTES_MAX`] bytes of the release text as plain text, with an ellipsis if cut.
pub fn release_notes(body: &str) -> String {
    let mut end = body.len().min(NOTES_MAX);
    while !body.is_char_boundary(end) {
        end -= 1;
    }
    let mut text = markdown_to_text(&body[..end]);
    if end < body.len() {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push('\u{2026}');
    }
    text
}

/// Turns Markdown into plain text. Links and images keep their text, bullets become `- ` and
/// blank lines never come in pairs. Single underscores stay, as they are common in names.
pub fn markdown_to_text(md: &str) -> String {
    let md = strip_html_comments(&md.replace("\r\n", "\n").replace('\r', "\n"));
    let mut out: Vec<String> = Vec::new();
    for raw in md.lines() {
        let line = raw.trim_end();
        let t = line.trim_start();
        // Code fences, rules and link definitions disappear.
        if t.starts_with("```") || t.starts_with("~~~") || is_rule(t) || is_link_definition(t) {
            continue;
        }
        let indent = &line[..line.len() - t.len()];
        let mut t = t;
        while let Some(r) = t.strip_prefix('>') {
            t = r.trim_start();
        }
        let heading = t.trim_start_matches('#');
        if heading.len() < t.len() && (heading.is_empty() || heading.starts_with(' ')) {
            t = heading.trim_start();
        }
        let (bullet, t) = match t.strip_prefix("* ").or_else(|| t.strip_prefix("+ ")) {
            Some(r) => ("- ", r),
            None => match t.strip_prefix("- ") {
                Some(r) => ("- ", r),
                None => ("", t),
            },
        };
        let text = inline_text(t);
        let line = format!("{}{bullet}{}", indent.replace('\t', "    "), text.trim_end());
        if line.trim().is_empty() {
            if out.last().is_some_and(|l| !l.is_empty()) {
                out.push(String::new());
            }
        } else {
            out.push(line);
        }
    }
    while out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    out.join("\n")
}

fn strip_html_comments(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("<!--") {
        out.push_str(&rest[..i]);
        rest = match rest[i..].find("-->") {
            Some(j) => &rest[i + j + 3..],
            None => "",
        };
    }
    out.push_str(rest);
    out
}

fn is_rule(t: &str) -> bool {
    let c: Vec<char> = t.chars().filter(|c| !c.is_whitespace()).collect();
    c.len() >= 3 && ['-', '*', '_'].iter().any(|&m| c.iter().all(|&ch| ch == m))
}

/// `[label]: https://…`
fn is_link_definition(t: &str) -> bool {
    t.starts_with('[') && t.find("]:").is_some_and(|i| !t[1..i].contains(']'))
}

/// Removes the inline marks of one line. Links and images keep their text, autolinks keep their
/// address, and HTML tags and emphasis or code marks go.
fn inline_text(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let image = c == '!' && chars.get(i + 1) == Some(&'[');
        if c == '[' || image {
            let open = if image { i + 1 } else { i };
            if let Some(close) = find(&chars, open + 1, ']') {
                let label: String = chars[open + 1..close].iter().collect();
                let after = chars.get(close + 1);
                let end = match after {
                    Some('(') => find(&chars, close + 2, ')'),
                    Some('[') => find(&chars, close + 2, ']'),
                    _ => None,
                };
                if let Some(end) = end {
                    out.push_str(&inline_text(&label));
                    i = end + 1;
                    continue;
                }
            }
        }
        if c == '<'
            && let Some(close) = find(&chars, i + 1, '>')
        {
            let inner: String = chars[i + 1..close].iter().collect();
            if inner.starts_with("http://") || inner.starts_with("https://") || inner.starts_with("mailto:") {
                out.push_str(&inner);
                i = close + 1;
                continue;
            }
            if inner.starts_with(|ch: char| ch.is_ascii_alphabetic() || ch == '/') {
                i = close + 1;
                continue;
            }
        }
        if c == '*' || c == '`' {
            i += 1;
            continue;
        }
        if (c == '_' || c == '~') && chars.get(i + 1) == Some(&c) {
            i += 2;
            continue;
        }
        if c.is_control() && c != '\t' {
            i += 1;
            continue;
        }
        out.push(if c == '\t' { ' ' } else { c });
        i += 1;
    }
    out
}

fn find(chars: &[char], from: usize, c: char) -> Option<usize> {
    chars.get(from..)?.iter().position(|&x| x == c).map(|p| from + p)
}

// ---------------------------------------------------------------------------
// Start-up default
// ---------------------------------------------------------------------------

/// Reads `check_updates_at_start` from the text of the installer's `install-defaults.json`.
pub fn install_default(text: &str) -> Option<bool> {
    serde_json::from_str::<Value>(text).ok()?.get("check_updates_at_start")?.as_bool()
}

/// Whether to check at start. The user's own choice wins, then the installer's, and the default
/// is on.
pub fn check_at_start(setting: Option<bool>, install_defaults: Option<&str>) -> bool {
    setting.or_else(|| install_defaults.and_then(install_default)).unwrap_or(true)
}

/// The text of `install-defaults.json` next to the exe, if there is one.
pub fn read_install_defaults() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    std::fs::read_to_string(exe.parent()?.join(INSTALL_DEFAULTS)).ok()
}

// ---------------------------------------------------------------------------
// Fetching
// ---------------------------------------------------------------------------

/// One HTTP GET. An implementation sends `user_agent` and `headers` and nothing else that
/// identifies anyone, and gives up after `timeout`. A status other than 200 fails with the error
/// `HTTP <status>`, which [`http_status`] reads back, and so does a body over `limit` bytes.
pub trait Fetch: Send + Sync {
    fn get(
        &self,
        url: &str,
        user_agent: &str,
        headers: &[(&str, &str)],
        timeout: Duration,
        limit: usize,
    ) -> Result<Vec<u8>, String>;
}

/// WinHTTP, so TLS, certificates and the proxy settings all come from Windows. It sends no
/// cookies and never the user's credentials.
pub struct NativeFetch;

impl Fetch for NativeFetch {
    fn get(
        &self,
        url: &str,
        user_agent: &str,
        headers: &[(&str, &str)],
        timeout: Duration,
        limit: usize,
    ) -> Result<Vec<u8>, String> {
        #[cfg(windows)]
        {
            winhttp::get(&split_url(url)?, user_agent, headers, timeout, limit)
        }
        #[cfg(not(windows))]
        {
            let _ = (url, user_agent, headers, timeout, limit);
            Err("the update check is only available on Windows".into())
        }
    }
}

/// The status in a failed GET's `HTTP <status>` error, or `None` for any other error.
pub fn http_status(error: &str) -> Option<u16> {
    error.strip_prefix("HTTP ")?.parse().ok()
}

/// A fetcher that always fails, for screenshots and tests.
pub struct NoNetwork;

impl Fetch for NoNetwork {
    fn get(&self, _: &str, _: &str, _: &[(&str, &str)], _: Duration, _: usize) -> Result<Vec<u8>, String> {
        Err("this preview has no network access".into())
    }
}

/// Appends `chunk` to `body`, or fails when that would make it longer than `limit`.
pub fn append_limited(body: &mut Vec<u8>, chunk: &[u8], limit: usize) -> Result<(), String> {
    if body.len() + chunk.len() > limit {
        let size = if limit.is_multiple_of(1024 * 1024) {
            format!("{} MB", limit / (1024 * 1024))
        } else {
            format!("{} KB", limit / 1024)
        };
        return Err(format!("the reply is larger than {size}"));
    }
    body.extend_from_slice(chunk);
    Ok(())
}

// ---------------------------------------------------------------------------
// Running the check
// ---------------------------------------------------------------------------

/// The result shown in the settings, kept until the app closes.
#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    /// Not checked since the app started. A failed start-up check also stays here, as errors at
    /// start only go to the log.
    NotChecked,
    Checking,
    UpToDate {
        at: LocalTime,
    },
    Available {
        release: Release,
        at: LocalTime,
    },
    /// The last manual check failed, for the reason in [`Updates::failure`].
    Failed,
}

/// Why the last manual check failed, for the status line in the settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Failure {
    /// No answer, from a lost connection, a timeout or a failed TLS handshake.
    #[default]
    Network,
    /// HTTP 404, as the repository has no release yet.
    NoRelease,
    /// Any other status than 200, such as GitHub's rate limit with 403 or 429.
    Refused,
    /// The reply came but could not be read as a release.
    Unreadable,
}

/// A finished check, for the log.
#[derive(Debug, Clone, PartialEq)]
pub struct Finished {
    /// Started by the user rather than at start.
    pub manual: bool,
    /// What the check found, or why it failed.
    pub result: Result<Outcome, String>,
}

struct Running {
    rx: Receiver<Result<Vec<u8>, String>>,
    since: Instant,
    manual: bool,
}

/// The app's update check. It runs one request at a time and keeps the result until the next.
pub struct Updates {
    endpoint: Option<String>,
    repo: Option<Repo>,
    fetcher: Arc<dyn Fetch>,
    /// What the settings show.
    pub status: Status,
    /// Why the last manual check failed. Only meaningful while `status` is [`Status::Failed`].
    pub failure: Failure,
    running: Option<Running>,
    /// A check still running after this long is reported as timed out.
    pub deadline: Duration,
    /// The start-up check has run or was not wanted.
    pub start_done: bool,
}

impl Updates {
    /// Sets up the check without starting it. With no `endpoint` no request is ever made, and
    /// with no `repo` to check the reply against every reply fails.
    pub fn new(endpoint: Option<String>, repo: Option<Repo>, fetcher: Arc<dyn Fetch>) -> Self {
        Self {
            endpoint,
            repo,
            fetcher,
            status: Status::NotChecked,
            failure: Failure::default(),
            running: None,
            deadline: TIMEOUT + Duration::from_secs(2),
            start_done: false,
        }
    }

    /// Shows `status` as if a check had run, for screenshots. It never fetches.
    #[cfg(any(test, feature = "dev-tools"))]
    pub fn preview(status: Status, repo: Option<Repo>) -> Self {
        let mut u = Self::new(Some("preview".into()), repo, Arc::new(NoNetwork));
        u.status = status;
        u.start_done = true;
        u
    }

    /// False while the repository is a placeholder, when no request is ever made.
    pub fn available(&self) -> bool {
        self.endpoint.is_some()
    }

    /// True while a check runs or a preview shows one running.
    pub fn checking(&self) -> bool {
        self.in_flight() || self.status == Status::Checking
    }

    /// True while a real request is on its way.
    pub fn in_flight(&self) -> bool {
        self.running.is_some()
    }

    /// Whether the user can start a check.
    pub fn can_check(&self) -> bool {
        self.available() && !self.checking()
    }

    /// The release found, if any.
    pub fn release(&self) -> Option<&Release> {
        match &self.status {
            Status::Available { release, .. } => Some(release),
            _ => None,
        }
    }

    /// Starts a check on a background thread and wakes `ctx` when the result is in. `manual` marks
    /// a check the user started. Returns false if the repository is a placeholder or a check is
    /// already running.
    pub fn start(&mut self, manual: bool, ctx: Option<&eframe::egui::Context>) -> bool {
        let Some(url) = self.endpoint.clone().filter(|_| self.can_check()) else { return false };
        let (tx, rx) = mpsc::channel();
        let fetcher = self.fetcher.clone();
        let ctx = ctx.cloned();
        let spawned = std::thread::Builder::new().name("stompdeck-update".into()).spawn(move || {
            let reply = fetcher.get(&url, &user_agent(), &HEADERS, TIMEOUT, MAX_REPLY);
            let _ = tx.send(reply);
            if let Some(c) = ctx {
                c.request_repaint();
            }
        });
        if spawned.is_err() {
            return false;
        }
        self.running = Some(Running { rx, since: Instant::now(), manual });
        self.status = Status::Checking;
        true
    }

    /// Takes the result of a finished check, stamped with `now`. Call it once per frame.
    pub fn poll(&mut self, now: impl FnOnce() -> LocalTime) -> Option<Finished> {
        let run = self.running.as_ref()?;
        let reply = match run.rx.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) if run.since.elapsed() > self.deadline => Err("timed out".into()),
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("the check stopped without a result".into()),
        };
        let manual = run.manual;
        self.running = None;
        let failure = match &reply {
            Err(e) => match http_status(e) {
                Some(404) => Failure::NoRelease,
                Some(_) => Failure::Refused,
                None => Failure::Network,
            },
            Ok(_) => Failure::Unreadable,
        };
        let result = reply.and_then(|body| match &self.repo {
            Some(repo) => parse_latest(&body, Version::current(), repo),
            None => Err("the repository URL is not a GitHub repository".into()),
        });
        if result.is_err() {
            self.failure = failure;
        }
        self.status = match &result {
            Ok(Outcome::UpToDate { .. }) => Status::UpToDate { at: now() },
            Ok(Outcome::Available(r)) => Status::Available { release: r.clone(), at: now() },
            Err(_) if manual => Status::Failed,
            Err(_) => Status::NotChecked,
        };
        Some(Finished { manual, result })
    }

    /// The version for the update pill, unless no release was found or the user skipped it.
    pub fn pill_version(&self, skipped: Option<&str>) -> Option<Version> {
        let v = self.release()?.version;
        (skipped.and_then(Version::parse) != Some(v)).then_some(v)
    }
}

/// The log line for a finished check, at Info or, for a failed check, at Warn.
pub fn log_line(f: &Finished) -> (Dir, String) {
    let when = if f.manual { "update check" } else { "update check at start" };
    match &f.result {
        Ok(Outcome::Available(r)) => (
            Dir::Info,
            format!(
                "{when}: version {} is available, you have {}, download page {}",
                r.version,
                Version::current(),
                r.url
            ),
        ),
        Ok(Outcome::UpToDate { tag, newest: Some(_) }) => {
            (Dir::Info, format!("{when}: up to date (latest release {tag})"))
        }
        Ok(Outcome::UpToDate { tag, newest: None }) => (
            Dir::Info,
            format!(
                "{when}: the latest release tag \"{tag}\" is not a plain version, so no update is offered"
            ),
        ),
        Err(e) => (Dir::Warn, format!("{when} failed: {e}")),
    }
}

/// The update status line in the settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatusLine {
    /// Shown as it is.
    Plain(String),
    /// "Version x is available", the current version and a link to the download page.
    Available { version: String, current: String },
    /// Shown in amber.
    Warn(String),
}

/// Shown while the repository is not published.
pub const NOT_PUBLISHED: &str = "Update check is not available yet: the repository is not published.";
/// A manual check got no answer.
pub const COULD_NOT_REACH: &str = "Could not reach GitHub. Check your internet connection and try again.";
/// The repository has no release.
pub const NO_RELEASE: &str = "No release has been published yet.";
/// GitHub answered with an error.
pub const REFUSED: &str = "GitHub refused the request. Try again later.";
/// GitHub's answer was not a release.
pub const UNREADABLE: &str = "GitHub's reply could not be read.";

/// The status line for the current state. `now` decides whether a check was today.
pub fn status_line(u: &Updates, now: LocalTime) -> StatusLine {
    let current = Version::current();
    if !u.available() {
        return StatusLine::Plain(NOT_PUBLISHED.into());
    }
    match &u.status {
        Status::Checking => StatusLine::Plain("Checking GitHub\u{2026}".into()),
        Status::NotChecked => StatusLine::Plain(format!("You have version {current} \u{b7} not checked yet")),
        Status::UpToDate { at } => StatusLine::Plain(format!(
            "You have the latest version ({current}) \u{b7} {}",
            checked_text(*at, now)
        )),
        Status::Available { release, .. } => {
            StatusLine::Available { version: release.version.to_string(), current: current.to_string() }
        }
        Status::Failed => StatusLine::Warn(
            match u.failure {
                Failure::Network => COULD_NOT_REACH,
                Failure::NoRelease => NO_RELEASE,
                Failure::Refused => REFUSED,
                Failure::Unreadable => UNREADABLE,
            }
            .into(),
        ),
    }
}

#[cfg(test)]
mod tests;
