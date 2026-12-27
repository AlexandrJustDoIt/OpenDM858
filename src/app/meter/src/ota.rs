// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Updates over the network: the project's releases on GitHub (docs/dm858-build.md, Version and releases).
//!
//! A stable version is a tag `vMAJOR.MINOR.PATCH`; an early version of it has `-early` after that, with a number where
//! there are several (`-early.2`), and comes before it. A release's update is the asset [`GEL`], checked against the
//! SHA-256 GitHub gives for it as it downloads. The meter is offered the newest version of its channel, when that is
//! newer than the one running ([`newest`]); the stable versions before that one are there to go back to ([`older`]).
//!
//! The check and the download run on threads of their own (`app::ota`) and report on a channel ([`Event`]), which the
//! app polls each turn. HTTPS is rustls with ring's crypto and Mozilla's root certificates built in (the meter has no
//! certificate store); a request names the program and its version, nothing about the meter.
//!
//! For trying it out: `OPEN_DM_UPDATE_URL` points the check at another server (plain http only on this machine - the
//! tests' server), and `OPEN_DM_UPDATE_AS=0.0.4` makes the meter take itself for that version, so a meter that has the
//! newest is offered it again.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

/// The project whose releases the meter follows.
pub const REPO: &str = "AlexandrJustDoIt/OpenDM858";
/// A release's update: the GEL the USB stick and the network upload install too.
pub const GEL: &str = "OpenDM858Update.GEL";
/// Where a download lands (the network upload's files go here too).
pub const DIR: &str = "/tmp/opendm858-updates";
/// GitHub's API, unless `OPEN_DM_UPDATE_URL` says otherwise.
const API: &str = "https://api.github.com";
/// How many releases a page of GitHub's list holds, the most it gives; and the most pages asked for.
const PER_PAGE: usize = 100;
const PAGES: usize = 20;

/// How far a version is: an early one, with its number (0 without one), or the stable one after them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stage {
    Early(u32),
    Stable,
}

/// A release's version, as its tag and `src/app/meter/Cargo.toml` write it. (Its order is its fields' order.)
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    pub stage: Stage,
}

impl Version {
    /// `v1.2.3`, `1.2.3-early`, `v1.2.3-early.4`; `None` for anything else.
    pub fn parse(s: &str) -> Option<Version> {
        let s = s.trim();
        let s = s.strip_prefix('v').unwrap_or(s);
        let (nums, stage) = match s.split_once("-early") {
            Some((nums, "")) => (nums, Stage::Early(0)),
            Some((nums, n)) => (nums, Stage::Early(number(n.strip_prefix('.')?)?)),
            None => (s, Stage::Stable),
        };
        let mut it = nums.split('.');
        let (major, minor, patch) = (number(it.next()?)?, number(it.next()?)?, number(it.next()?)?);
        it.next().is_none().then_some(Version { major, minor, patch, stage })
    }

    /// The version this program runs: its own, or `OPEN_DM_UPDATE_AS`'s.
    pub fn running() -> Version {
        std::env::var("OPEN_DM_UPDATE_AS")
            .ok()
            .and_then(|v| Version::parse(&v))
            .or_else(|| Version::parse(env!("CARGO_PKG_VERSION")))
            .unwrap_or(Version { major: 0, minor: 0, patch: 0, stage: Stage::Stable })
    }
}

/// Digits only (`str::parse` would take a sign).
fn number(s: &str) -> Option<u32> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok()).flatten()
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        match self.stage {
            Stage::Stable => Ok(()),
            Stage::Early(0) => write!(f, "-early"),
            Stage::Early(n) => write!(f, "-early.{n}"),
        }
    }
}

/// Which versions the meter is offered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Channel {
    /// the stable ones
    #[default]
    Stable,
    /// the early ones too
    Early,
}

impl Channel {
    pub const ALL: [Channel; 2] = [Channel::Stable, Channel::Early];

    pub fn name(self) -> &'static str {
        match self {
            Channel::Stable => "Stable",
            Channel::Early => "Early",
        }
    }

    /// The word the settings file and the scripts use.
    pub fn word(self) -> &'static str {
        match self {
            Channel::Stable => "stable",
            Channel::Early => "early",
        }
    }

    /// The channel a word names; `rc` and `beta` ask for versions before their time too.
    pub fn parse(w: &str) -> Option<Channel> {
        match w.trim().to_ascii_lowercase().as_str() {
            "stable" => Some(Channel::Stable),
            "early" | "rc" | "beta" => Some(Channel::Early),
            _ => None,
        }
    }

    /// Whether `v` is offered on this channel.
    pub fn takes(self, v: Version) -> bool {
        self == Channel::Early || v.stage == Stage::Stable
    }
}

/// A release on GitHub that has an update for the meter.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: Version,
    pub tag: String,
    /// its title on GitHub
    pub name: String,
    /// when it was published: `YYYY-MM-DD`
    pub date: String,
    /// its notes, as written on GitHub (markdown)
    pub notes: String,
    pub gel: Asset,
}

/// The update file of a release.
#[derive(Clone, Debug, PartialEq)]
pub struct Asset {
    pub url: String,
    pub size: u64,
    pub sha256: [u8; 32],
}

/// The entries of GitHub's answer `json`, a page of its list of releases.
fn entries(json: &str) -> Result<Vec<serde_json::Value>, String> {
    serde_json::from_str(json).map_err(|e| format!("GitHub's answer is not a list of releases: {e}"))
}

/// The releases among `entries` that have an update for the meter, the newest version first.
fn releases<'a>(entries: impl IntoIterator<Item = &'a serde_json::Value>) -> Vec<Release> {
    let mut list: Vec<Release> = entries.into_iter().filter_map(release).collect();
    list.sort_by_key(|r| std::cmp::Reverse(r.version));
    list
}

/// The releases of GitHub's list `json`, as [`check`] gives them (a script's, from a file).
pub fn read(json: &str) -> Result<Vec<Release>, String> {
    Ok(releases(&entries(json)?))
}

/// The version the meter is offered from `list` ([`check`]'s): the newest on `channel`, when it is newer than `running`.
pub fn newest(list: &[Release], channel: Channel, running: Version) -> Option<&Release> {
    list.iter().find(|r| channel.takes(r.version)).filter(|r| r.version > running)
}

/// The stable versions of `list` ([`check`]'s) before `running`, the newest first.
pub fn older(list: &[Release], running: Version) -> impl Iterator<Item = &Release> {
    list.iter().filter(move |r| r.version.stage == Stage::Stable && r.version < running)
}

/// One release from GitHub's answer; `None` for a draft, a tag that is no version, or one without the update and its
/// SHA-256 (nothing unchecked is ever offered).
fn release(v: &serde_json::Value) -> Option<Release> {
    if v["draft"].as_bool().unwrap_or(false) {
        return None;
    }
    let tag = v["tag_name"].as_str()?;
    let version = Version::parse(tag)?;
    let asset = v["assets"].as_array()?.iter().find(|a| a["name"].as_str() == Some(GEL))?;
    let sha256 = hex32(asset["digest"].as_str()?.strip_prefix("sha256:")?)?;
    Some(Release {
        version,
        tag: tag.to_string(),
        name: v["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(tag).to_string(),
        date: v["published_at"].as_str().unwrap_or("").chars().take(10).collect(),
        notes: v["body"].as_str().unwrap_or("").to_string(),
        gel: Asset { url: asset["browser_download_url"].as_str()?.to_string(), size: asset["size"].as_u64()?, sha256 },
    })
}

/// 64 hex digits to their 32 bytes.
fn hex32(s: &str) -> Option<[u8; 32]> {
    let s = s.as_bytes();
    if s.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(std::str::from_utf8(&s[2 * i..2 * i + 2]).ok()?, 16).ok()?;
    }
    Some(out)
}

/// Where the releases are asked for: GitHub's API, or `OPEN_DM_UPDATE_URL`.
pub fn api() -> String {
    std::env::var("OPEN_DM_UPDATE_URL").map_or_else(|_| API.to_string(), |u| u.trim_end_matches('/').to_string())
}

/// HTTPS, or plain http to this machine only (the tests' server).
fn allowed(url: &str) -> Result<(), String> {
    let local = ["http://127.0.0.1", "http://localhost", "http://[::1]"]
        .iter()
        .any(|p| url.strip_prefix(p).is_some_and(|r| r.is_empty() || r.starts_with([':', '/'])));
    if url.starts_with("https://") || local {
        Ok(())
    } else {
        Err(format!("{url}: not HTTPS"))
    }
}

/// TLS needs the right time: before the clock is set (it starts in 1970 without the RTC and a time server) every
/// certificate looks invalid, so say what is wrong instead.
pub fn clock_ok() -> Result<(), String> {
    // 2026-01-01
    const SINCE: u64 = 1_767_225_600;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    if now < SINCE {
        Err("the clock is not set yet".into())
    } else {
        Ok(())
    }
}

/// An HTTP client: ring's crypto, Mozilla's roots, the program's name, and time limits - `read` the longest a stalled
/// connection may stay silent.
fn agent(read: Duration) -> ureq::Agent {
    // rustls marks ring's provider deprecated because ring has no post-quantum key exchange: that keeps traffic secret
    // from a future quantum computer, and a release is public anyway - what an update needs is that it comes from
    // GitHub (its certificate) and arrives whole (GitHub's SHA-256), which ring does, without aws-lc's C build
    #[allow(deprecated)]
    let crypto = rustls::crypto::ring::default_provider();
    let tls = ureq::tls::TlsConfig::builder().unversioned_rustls_crypto_provider(Arc::new(crypto)).build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .user_agent(format!("OpenDM858/{}", env!("CARGO_PKG_VERSION")))
        .timeout_resolve(Some(Duration::from_secs(10)))
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_per_read(Some(read))
        .build()
        .into()
}

/// What went wrong with a request, as the menu says it.
fn net_error(e: ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(403 | 429) => "GitHub refused for now (too many requests) - try later".into(),
        ureq::Error::StatusCode(n) => format!("GitHub answered {n}"),
        ureq::Error::HostNotFound => "no connection to GitHub (name not found)".into(),
        ureq::Error::Timeout(_) => "GitHub did not answer in time".into(),
        ureq::Error::Io(e) => format!("no connection to GitHub ({e})"),
        e => e.to_string(),
    }
}

/// Asks `api` for the releases that have an update, all of them, the newest version first.
pub fn check(api: &str) -> Result<Vec<Release>, String> {
    clock_ok()?;
    let agent = agent(Duration::from_secs(30));
    let mut all = Vec::new();
    for page in 1..=PAGES {
        let url = format!("{api}/repos/{REPO}/releases?per_page={PER_PAGE}&page={page}");
        allowed(&url)?;
        let mut answer = agent.get(&url).header("Accept", "application/vnd.github+json").call().map_err(net_error)?;
        let json = answer.body_mut().with_config().limit(8 << 20).read_to_string().map_err(net_error)?;
        let got = entries(&json)?;
        let last = got.len() < PER_PAGE;
        all.extend(got);
        if last {
            break;
        }
    }
    Ok(releases(&all))
}

/// Fetches the release's update into `dir`, its size and SHA-256 checked as it comes, `progress(done, total)` as it
/// goes. The file is there - [`GEL`] in `dir` - only once it checked out; anything else is deleted.
pub fn download(r: &Release, dir: &Path, progress: &mut dyn FnMut(u64, u64)) -> Result<PathBuf, String> {
    clock_ok()?;
    allowed(&r.gel.url)?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let (part, done) = (dir.join(format!("{GEL}.part")), dir.join(GEL));
    let _ = std::fs::remove_file(&done);
    let got = fetch(r, &part, progress);
    if got.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    got?;
    std::fs::rename(&part, &done).map_err(|e| format!("{}: {e}", done.display()))?;
    Ok(done)
}

fn fetch(r: &Release, part: &Path, progress: &mut dyn FnMut(u64, u64)) -> Result<(), String> {
    let mut answer = agent(Duration::from_secs(60)).get(&r.gel.url).call().map_err(net_error)?;
    let mut body = answer.body_mut().with_config().limit(r.gel.size + 1).reader();
    let mut file = std::fs::File::create(part).map_err(|e| format!("{}: {e}", part.display()))?;
    let (mut hash, mut done, mut buf) = (Sha256::new(), 0u64, vec![0u8; 64 * 1024]);
    loop {
        let n = body.read(&mut buf).map_err(|e| format!("the download broke off ({e})"))?;
        if n == 0 {
            break;
        }
        done += n as u64;
        if done > r.gel.size {
            return Err(format!("the update is larger than the {} bytes GitHub gives", r.gel.size));
        }
        hash.update(&buf[..n]);
        file.write_all(&buf[..n]).map_err(|e| format!("{}: {e}", part.display()))?;
        progress(done, r.gel.size);
    }
    if done != r.gel.size {
        return Err(format!("the download ended at {done} of {} bytes", r.gel.size));
    }
    if hash.finalize().as_slice() != r.gel.sha256 {
        return Err("the update is not the file GitHub gives (its SHA-256 differs) - not installed".into());
    }
    Ok(())
}

/// What the update threads report.
#[derive(Debug)]
pub enum Event {
    /// The check: every release with an update, the newest version first.
    Checked(Result<Vec<Release>, String>),
    /// The download of a version so far: bytes done, of the total.
    Progress(Version, u64, u64),
    /// The download of a version: the checked file.
    Downloaded(Version, Result<PathBuf, String>),
}

/// `opendm858 --update-check [--channel stable|early] [--download]`: the stable versions the meter could go back to and
/// what it would be offered, and with `--download` that update fetched and checked into [`DIR`] (nothing is installed).
pub fn cli(channel: Option<&str>, fetch: bool) {
    let channel = match channel.map(Channel::parse) {
        Some(Some(c)) => c,
        Some(None) => {
            eprintln!("opendm858: --channel stable or early");
            std::process::exit(2);
        }
        None => Channel::Stable,
    };
    let running = Version::running();
    println!("running {running}, channel {}, asking {}", channel.name(), api());
    let list = check(&api()).unwrap_or_else(|e| {
        eprintln!("opendm858: {e}");
        std::process::exit(1);
    });
    let back: Vec<String> = older(&list, running).map(|r| r.version.to_string()).collect();
    println!("older stable versions: {}", if back.is_empty() { "none".into() } else { back.join(", ") });
    let Some(found) = newest(&list, channel, running) else {
        println!("up to date");
        return;
    };
    println!("{} ({}), {}, {} bytes: {}", found.version, found.tag, found.date, found.gel.size, found.gel.url);
    if fetch {
        let t = std::time::Instant::now();
        match download(found, Path::new(DIR), &mut |_, _| {}) {
            Ok(p) => println!("downloaded and checked: {} in {:.1} s", p.display(), t.elapsed().as_secs_f64()),
            Err(e) => {
                eprintln!("opendm858: {e}");
                std::process::exit(1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap_or_else(|| panic!("{s}"))
    }

    #[test]
    fn versions_read_like_the_tags_and_the_early_ones_come_first() {
        assert_eq!(v("v0.0.5"), Version { major: 0, minor: 0, patch: 5, stage: Stage::Stable });
        assert_eq!(v("0.1.2-early").stage, Stage::Early(0));
        assert_eq!(v("v0.1.2-early.3"), Version { major: 0, minor: 1, patch: 2, stage: Stage::Early(3) });
        for bad in [
            "",
            "v1",
            "v1.2",
            "v1.2.3.4",
            "v1.2.x",
            "v+1.2.3",
            "1.2.3-",
            "v1.2.3-beta",
            "v1.2.3-RC1",
            "v1.2.3-early2",
            "v1.2.3-early.",
            "v1.2.3-early.x",
            "v1.2.3-early.1.2",
            "nightly",
        ] {
            assert_eq!(Version::parse(bad), None, "{bad:?}");
        }
        let order =
            ["v0.0.5", "v0.0.6-early", "v0.0.6-early.2", "v0.0.6-early.10", "v0.0.6", "v0.0.10-early", "v0.1.0"];
        for w in order.windows(2) {
            assert!(v(w[0]) < v(w[1]), "{} < {}", w[0], w[1]);
        }
        for own in ["0.0.6", "0.0.6-early", "0.0.6-early.2", env!("CARGO_PKG_VERSION")] {
            assert_eq!(v(own).to_string(), own, "written as it was read");
        }
    }

    #[test]
    fn a_channel_and_its_word() {
        assert!(Channel::Stable.takes(v("0.0.6")) && !Channel::Stable.takes(v("0.0.6-early.2")));
        assert!(Channel::Early.takes(v("0.0.6")) && Channel::Early.takes(v("0.0.6-early.2")));
        for c in Channel::ALL {
            assert_eq!(Channel::parse(c.word()), Some(c));
        }
        assert_eq!((Channel::parse("rc"), Channel::parse("beta")), (Some(Channel::Early), Some(Channel::Early)));
        assert_eq!(Channel::parse("nightly"), None);
    }

    /// A release as GitHub's API lists it (the fields the meter reads).
    fn entry(tag: &str, draft: bool, gel: Option<&str>) -> String {
        let asset = gel.map_or(String::new(), |digest| {
            format!(
                r#"{{"name": "{GEL}", "size": 14340591, "digest": "{digest}",
                    "browser_download_url": "https://github.com/{REPO}/releases/download/{tag}/{GEL}"}},"#
            )
        });
        format!(
            r#"{{"tag_name": "{tag}", "name": "OpenDM858 {tag}", "draft": {draft}, "prerelease": false,
                "published_at": "2026-12-10T16:47:33Z", "body": "notes of {tag}",
                "assets": [{asset} {{"name": "opendm858-boot.img", "size": 1, "digest": "sha256:00"}}]}}"#
        )
    }

    const GOOD: &str = "sha256:ad813070ad3beccfeed3b39d15c98815295e3e0ab20036068fc8fc13816a212b";

    #[test]
    fn the_newest_of_the_channel_is_offered_and_the_stable_ones_before_are_the_way_back() {
        let list = [
            entry("v0.0.5", false, Some(GOOD)),
            entry("v0.0.7-early", false, Some(GOOD)),
            entry("v0.0.6", false, Some(GOOD)),
            entry("v0.0.6-early.2", false, Some(GOOD)),
            entry("v0.0.7-early.2", false, None),
            entry("v0.0.7-early.3", false, Some("md5:1234")),
            entry("v0.0.8", true, Some(GOOD)),
            entry("nightly", false, Some(GOOD)),
            entry("v0.0.4", false, Some(GOOD)),
        ];
        let list = read(&format!("[{}]", list.join(","))).unwrap();
        let tags: Vec<&str> = list.iter().map(|r| r.tag.as_str()).collect();
        assert_eq!(
            tags,
            ["v0.0.7-early", "v0.0.6", "v0.0.6-early.2", "v0.0.5", "v0.0.4"],
            "no draft, no tag that is no version, none without its update and SHA-256"
        );
        let offer = |c, running| newest(&list, c, v(running)).map(|r| r.tag.as_str());
        assert_eq!(offer(Channel::Stable, "0.0.4"), Some("v0.0.6"), "the newest at once, not the next one");
        assert_eq!(offer(Channel::Stable, "0.0.6-early.2"), Some("v0.0.6"), "an early version leads to its stable one");
        assert_eq!(offer(Channel::Stable, "0.0.6"), None, "nothing newer that is stable");
        assert_eq!(offer(Channel::Early, "0.0.6"), Some("v0.0.7-early"));
        assert_eq!(offer(Channel::Stable, "0.0.7-early"), None, "an older version is never offered");
        assert_eq!(offer(Channel::Early, "0.0.7-early"), None, "nor the one that runs");
        let back = |running| older(&list, v(running)).map(|r| r.tag.as_str()).collect::<Vec<_>>();
        assert_eq!(back("0.0.7-early"), ["v0.0.6", "v0.0.5", "v0.0.4"], "stable ones only, the newest first");
        assert_eq!(back("0.0.6"), ["v0.0.5", "v0.0.4"]);
        assert_eq!(back("0.0.4"), [""; 0]);
        let r = &list[3];
        assert_eq!((r.date.as_str(), r.notes.as_str(), r.gel.size), ("2026-12-10", "notes of v0.0.5", 14340591));
        assert_eq!(r.gel.sha256[..3], [0xad, 0x81, 0x30]);
        assert!(read("{\"message\": \"Not Found\"}").is_err());
    }

    #[test]
    fn only_https_or_this_machine() {
        assert!(allowed("https://api.github.com/x").is_ok());
        assert!(allowed("http://127.0.0.1:8080/x").is_ok() && allowed("http://localhost/x").is_ok());
        assert!(allowed("http://github.com/x").is_err() && allowed("http://127.0.0.1.example.com/x").is_err());
        assert!(allowed("ftp://x").is_err());
    }

    /// A server on this machine giving every request `answer`'s (head and body) for what it asks, as often as asked.
    fn serve_by(answer: impl Fn(&str) -> Vec<u8> + Send + 'static) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for mut s in l.incoming().flatten() {
                let mut req = [0u8; 4096];
                let n = s.read(&mut req).unwrap_or(0);
                let _ = s.write_all(&answer(&String::from_utf8_lossy(&req[..n])));
            }
        });
        format!("http://{addr}")
    }

    /// The same with one answer to everything.
    fn serve(answer: Vec<u8>) -> String {
        serve_by(move |_| answer.clone())
    }

    fn http(body: &[u8]) -> Vec<u8> {
        let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
        let mut a = head.into_bytes();
        a.extend_from_slice(body);
        a
    }

    fn release_of(url: String, body: &[u8], sha256: [u8; 32]) -> Release {
        Release {
            version: v("v9.9.9"),
            tag: "v9.9.9".into(),
            name: "test".into(),
            date: String::new(),
            notes: String::new(),
            gel: Asset { url, size: body.len() as u64, sha256 },
        }
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("opendm858-ota-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn a_download_lands_only_when_its_size_and_sha256_check_out() {
        let body: Vec<u8> = (0..300_000u32).map(|i| (i * 7) as u8).collect();
        let sha: [u8; 32] = Sha256::digest(&body).into();
        let url = format!("{}/{GEL}", serve(http(&body)));
        let dir = tmp("good");
        let mut seen = Vec::new();
        let p = download(&release_of(url.clone(), &body, sha), &dir, &mut |d, t| seen.push((d, t))).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), body);
        assert_eq!(seen.last(), Some(&(body.len() as u64, body.len() as u64)));
        // another SHA-256: refused, and nothing left behind
        let dir = tmp("bad");
        let mut wrong = sha;
        wrong[0] ^= 1;
        let e = download(&release_of(url.clone(), &body, wrong), &dir, &mut |_, _| {}).unwrap_err();
        assert!(e.contains("SHA-256"), "{e}");
        assert!(!dir.join(GEL).exists() && !dir.join(format!("{GEL}.part")).exists());
        // shorter than GitHub says: refused
        let mut short = release_of(url, &body, sha);
        short.gel.size += 10;
        assert!(download(&short, &dir, &mut |_, _| {}).unwrap_err().contains("ended at"));
        let _ = std::fs::remove_dir_all(tmp("good"));
    }

    #[test]
    fn the_check_reads_every_page_of_the_list() {
        // a full page of early versions, and the only stable one on the page after it
        let first: Vec<String> =
            (0..PER_PAGE).map(|n| entry(&format!("v0.0.6-early.{n}"), false, Some(GOOD))).collect();
        let (first, second) = (first.join(","), entry("v0.0.5", false, Some(GOOD)));
        let api = serve_by(move |ask| {
            let page = ask.split_whitespace().nth(1).and_then(|url| url.split_once("&page=")).map(|(_, n)| n);
            let list = match page {
                Some("1") => first.as_str(),
                Some("2") => second.as_str(),
                _ => panic!("asked for {ask:?}"),
            };
            http(format!("[{list}]").as_bytes())
        });
        let list = check(&api).unwrap();
        assert_eq!(list.len(), PER_PAGE + 1);
        assert_eq!((list[0].tag.as_str(), list[PER_PAGE].tag.as_str()), ("v0.0.6-early.99", "v0.0.5"));
        let refused = serve(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec());
        assert!(check(&refused).unwrap_err().contains("too many requests"));
        assert!(check("http://example.com").unwrap_err().contains("not HTTPS"));
    }
}
