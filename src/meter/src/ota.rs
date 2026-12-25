// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Updates over the network: the project's releases on GitHub (docs/dm858-build.md, Version and releases).
//!
//! A release is a tag `vMAJOR.MINOR.PATCH`, a release candidate has `-RC` after it and a beta `-beta` (a number may
//! follow: `-RC2`, `-beta.3`); for one version a beta comes before the release candidates and they before the
//! release. Its update is the asset [`GEL`], checked against the SHA-256 GitHub gives for it as it downloads. The
//! channel decides what the meter is offered: Stable the releases, Release candidates those and the RCs, Beta all
//! three - never a version older than or equal to the one running.
//!
//! The check and the download run on threads of their own (`app::ota`) and report on a channel ([`Event`]), which the
//! app polls each turn. HTTPS is rustls with ring's crypto and Mozilla's root certificates built in (the meter has no
//! certificate store); a request names the program and its version, nothing about the meter.
//!
//! For trying it out: `OPEN_DM_UPDATE_URL` points the check at another server (plain http only on this machine - the
//! tests' server), and `OPEN_DM_UPDATE_AS=0.0.4` makes the meter take itself for that version, so a meter that has the
//! newest is offered it again.

use std::cmp::Ordering;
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

/// How far a version is from its release: a beta, a release candidate, or the release itself - in that order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stage {
    Beta,
    Rc,
    Final,
}

/// A release's version, as its tag and `src/meter/Cargo.toml` write it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    pub stage: Stage,
    /// the number after `-RC` or `-beta` (0 without one)
    pub n: u32,
}

impl Version {
    /// `v0.0.6`, `0.0.6-RC`, `v0.0.6-rc2`, `v0.0.6-beta.3` (case aside); `None` for anything else.
    pub fn parse(s: &str) -> Option<Version> {
        let s = s.trim();
        let s = s.strip_prefix(['v', 'V']).unwrap_or(s);
        let (nums, pre) = match s.split_once('-') {
            Some((a, b)) => (a, Some(b)),
            None => (s, None),
        };
        let mut it = nums.split('.');
        let (major, minor, patch) = (number(it.next()?)?, number(it.next()?)?, number(it.next()?)?);
        if it.next().is_some() {
            return None;
        }
        let (stage, n) = match pre {
            None => (Stage::Final, 0),
            Some(p) => {
                let p = p.to_ascii_lowercase();
                let (stage, rest) = match p.strip_prefix("beta") {
                    Some(r) => (Stage::Beta, r),
                    None => (Stage::Rc, p.strip_prefix("rc")?),
                };
                let rest = rest.strip_prefix('.').unwrap_or(rest);
                (stage, if rest.is_empty() { 0 } else { number(rest)? })
            }
        };
        Some(Version { major, minor, patch, stage, n })
    }

    /// The version this program runs: its own, or `OPEN_DM_UPDATE_AS`'s.
    pub fn running() -> Version {
        std::env::var("OPEN_DM_UPDATE_AS")
            .ok()
            .and_then(|v| Version::parse(&v))
            .or_else(|| Version::parse(env!("CARGO_PKG_VERSION")))
            .unwrap_or(Version { major: 0, minor: 0, patch: 0, stage: Stage::Final, n: 0 })
    }
}

/// Digits only (`str::parse` would take a sign).
fn number(s: &str) -> Option<u32> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok()).flatten()
}

impl Ord for Version {
    fn cmp(&self, o: &Self) -> Ordering {
        (self.major, self.minor, self.patch, self.stage, self.n).cmp(&(o.major, o.minor, o.patch, o.stage, o.n))
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        let n = if self.n > 0 { self.n.to_string() } else { String::new() };
        match self.stage {
            Stage::Final => Ok(()),
            Stage::Rc => write!(f, "-RC{n}"),
            Stage::Beta => write!(f, "-beta{n}"),
        }
    }
}

/// Which releases the meter is offered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Channel {
    /// the releases
    #[default]
    Stable,
    /// the releases and the release candidates
    Rc,
    /// the releases, the release candidates and the betas
    Beta,
}

impl Channel {
    pub const ALL: [Channel; 3] = [Channel::Stable, Channel::Rc, Channel::Beta];

    pub fn name(self) -> &'static str {
        match self {
            Channel::Stable => "Stable",
            Channel::Rc => "Release candidates",
            Channel::Beta => "Beta",
        }
    }

    /// The word the settings file and the scripts use.
    pub fn word(self) -> &'static str {
        match self {
            Channel::Stable => "stable",
            Channel::Rc => "rc",
            Channel::Beta => "beta",
        }
    }

    pub fn parse(w: &str) -> Option<Channel> {
        Channel::ALL.into_iter().find(|c| c.word().eq_ignore_ascii_case(w.trim()))
    }

    /// Whether a version at `stage` is offered on this channel.
    pub fn takes(self, stage: Stage) -> bool {
        match self {
            Channel::Stable => stage == Stage::Final,
            Channel::Rc => stage >= Stage::Rc,
            Channel::Beta => true,
        }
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

/// The release the meter should be offered, from GitHub's list of releases `json`: the newest on `channel` that is
/// newer than `running` and has its update with a SHA-256; `None` when there is none.
pub fn pick(json: &str, channel: Channel, running: Version) -> Result<Option<Release>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("GitHub's answer: {e}"))?;
    let list = v.as_array().ok_or("GitHub's answer is not a list of releases")?;
    Ok(list
        .iter()
        .filter_map(release)
        .filter(|r| channel.takes(r.version.stage) && r.version > running)
        .max_by_key(|r| r.version))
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

/// Asks `api` for the releases and picks the one for `channel` (see [`pick`]).
pub fn check(api: &str, channel: Channel, running: Version) -> Result<Option<Release>, String> {
    clock_ok()?;
    let url = format!("{api}/repos/{REPO}/releases?per_page=30");
    allowed(&url)?;
    let mut answer = agent(Duration::from_secs(30))
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(net_error)?;
    let json = answer.body_mut().with_config().limit(8 << 20).read_to_string().map_err(net_error)?;
    pick(&json, channel, running)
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
    /// The check: the release the meter is offered, if any.
    Checked(Result<Option<Release>, String>),
    /// The download so far: bytes done, of the total.
    Progress(u64, u64),
    /// The download: the checked file.
    Downloaded(Result<PathBuf, String>),
}

/// `opendm858 --update-check [--channel stable|rc|beta] [--download]`: what the meter would be offered, and with
/// `--download` the update fetched and checked into [`DIR`] (nothing is installed).
pub fn cli(channel: Option<&str>, fetch: bool) {
    let channel = match channel.map(Channel::parse) {
        Some(Some(c)) => c,
        Some(None) => {
            eprintln!("opendm858: --channel stable, rc or beta");
            std::process::exit(2);
        }
        None => Channel::Stable,
    };
    let running = Version::running();
    println!("running {running}, channel {}, asking {}", channel.name(), api());
    let found = match check(&api(), channel, running) {
        Ok(Some(r)) => r,
        Ok(None) => {
            println!("up to date");
            return;
        }
        Err(e) => {
            eprintln!("opendm858: {e}");
            std::process::exit(1);
        }
    };
    println!("{} ({}), {}, {} bytes: {}", found.version, found.tag, found.date, found.gel.size, found.gel.url);
    if fetch {
        let t = std::time::Instant::now();
        match download(&found, Path::new(DIR), &mut |_, _| {}) {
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
    fn versions_read_like_the_tags_and_order_beta_rc_release() {
        assert_eq!(v("v0.0.5"), Version { major: 0, minor: 0, patch: 5, stage: Stage::Final, n: 0 });
        assert_eq!(v("0.1.2-RC").stage, Stage::Rc);
        assert_eq!(v("v0.1.2-rc2").n, 2);
        assert_eq!(v("V0.1.2-Beta.3"), Version { major: 0, minor: 1, patch: 2, stage: Stage::Beta, n: 3 });
        for bad in ["", "v1", "v1.2", "v1.2.3.4", "v1.2.x", "v+1.2.3", "v1.2.3-alpha", "v1.2.3-rcx", "1.2.3-"] {
            assert_eq!(Version::parse(bad), None, "{bad:?}");
        }
        let order =
            ["v0.0.5", "v0.0.6-beta", "v0.0.6-beta.2", "v0.0.6-RC", "v0.0.6-RC2", "v0.0.6", "v0.0.10-beta", "v0.1.0"];
        for w in order.windows(2) {
            assert!(v(w[0]) < v(w[1]), "{} < {}", w[0], w[1]);
        }
        assert_eq!(v("v0.0.6-rc2").to_string(), "0.0.6-RC2");
        assert_eq!(v("v0.0.6-beta").to_string(), "0.0.6-beta");
        let own = env!("CARGO_PKG_VERSION");
        assert_eq!(Version::parse(own).map(|v| v.to_string()).as_deref(), Some(own), "this program's own version");
    }

    #[test]
    fn a_channel_takes_its_stage_and_the_steadier_ones() {
        assert!(Channel::Stable.takes(Stage::Final) && !Channel::Stable.takes(Stage::Rc));
        assert!(Channel::Rc.takes(Stage::Final) && Channel::Rc.takes(Stage::Rc) && !Channel::Rc.takes(Stage::Beta));
        assert!(Channel::ALL.iter().all(|c| c.takes(Stage::Final)) && Channel::Beta.takes(Stage::Beta));
        for c in Channel::ALL {
            assert_eq!(Channel::parse(c.word()), Some(c));
        }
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
    fn the_newest_release_on_the_channel_with_a_checked_update_is_picked() {
        let list = [
            entry("v0.0.7-beta", false, Some(GOOD)),
            entry("v0.0.6-RC2", false, Some(GOOD)),
            entry("v0.0.6-RC3", false, None),
            entry("v0.0.6-RC4", false, Some("md5:1234")),
            entry("v0.0.8", true, Some(GOOD)),
            entry("nightly", false, Some(GOOD)),
            entry("v0.0.5", false, Some(GOOD)),
            entry("v0.0.4", false, Some(GOOD)),
        ];
        let json = format!("[{}]", list.join(","));
        let at = |c: Channel, running: &str| pick(&json, c, v(running)).unwrap().map(|r| r.tag);
        assert_eq!(at(Channel::Stable, "0.0.4").as_deref(), Some("v0.0.5"));
        assert_eq!(at(Channel::Stable, "0.0.5"), None, "nothing newer: no draft, no RC");
        assert_eq!(at(Channel::Rc, "0.0.5").as_deref(), Some("v0.0.6-RC2"), "RC3 has no update, RC4 no SHA-256");
        assert_eq!(at(Channel::Beta, "0.0.5").as_deref(), Some("v0.0.7-beta"));
        assert_eq!(at(Channel::Stable, "0.0.6-RC2"), None, "never back to an older release");
        let r = pick(&json, Channel::Stable, v("0.0.4")).unwrap().unwrap();
        assert_eq!((r.date.as_str(), r.notes.as_str(), r.gel.size), ("2026-12-10", "notes of v0.0.5", 14340591));
        assert_eq!(r.gel.sha256[..3], [0xad, 0x81, 0x30]);
        assert!(pick("{\"message\": \"Not Found\"}", Channel::Stable, v("0.0.4")).is_err());
    }

    #[test]
    fn only_https_or_this_machine() {
        assert!(allowed("https://api.github.com/x").is_ok());
        assert!(allowed("http://127.0.0.1:8080/x").is_ok() && allowed("http://localhost/x").is_ok());
        assert!(allowed("http://github.com/x").is_err() && allowed("http://127.0.0.1.example.com/x").is_err());
        assert!(allowed("ftp://x").is_err());
    }

    /// A server on this machine answering every request with `answer` (head and body), as often as asked.
    fn serve(answer: Vec<u8>) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let mut s = s;
                let mut req = [0u8; 4096];
                let _ = s.read(&mut req);
                let _ = s.write_all(&answer);
            }
        });
        format!("http://{addr}")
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
    fn the_check_asks_the_api_and_picks() {
        let json = format!("[{},{}]", entry("v0.0.5", false, Some(GOOD)), entry("v0.0.6-RC", false, Some(GOOD)));
        let api = serve(http(json.as_bytes()));
        assert_eq!(check(&api, Channel::Stable, v("0.0.4")).unwrap().map(|r| r.tag).as_deref(), Some("v0.0.5"));
        assert_eq!(check(&api, Channel::Rc, v("0.0.5")).unwrap().map(|r| r.tag).as_deref(), Some("v0.0.6-RC"));
        let refused = serve(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec());
        assert!(check(&refused, Channel::Stable, v("0.0.4")).unwrap_err().contains("too many requests"));
        assert!(check("http://example.com", Channel::Stable, v("0.0.4")).unwrap_err().contains("not HTTPS"));
    }
}
