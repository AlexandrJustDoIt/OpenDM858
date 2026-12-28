// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Updates over the network, the app's side (the releases and the downloads are `crate::ota`): one look after each
//! start once the network and the clock are up, *Check now*, the popup about a release - a newer one found, or an older
//! one picked from Settings > Updates > Older versions - with its notes on a second tab, and the download that ends in
//! the usual "Install this update?" question.

use log::{info, warn};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use crate::ota::{self, Channel, Event, Release, Stage, Version};

use super::{App, Overlay, Screen};

/// What Check now and Download say in an app without network (a script's).
const OFFLINE: &str = "no network in a script";

/// How long after the start the look waits for a network and a set clock before it gives up (until *Check now*).
const START_WAIT: Duration = Duration::from_secs(600);

/// The update popup's tabs: the release, and what is new in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UpdateTab {
    #[default]
    Update,
    Notes,
}

/// What the update popup says of its release (ui/overlays.slint `UpdatePopup`).
#[derive(Clone, Debug, PartialEq)]
pub struct UpdateWords {
    /// "OpenDM858 9.0.0", and what it is: a new release, an early version, an older one
    pub title: String,
    pub kind: &'static str,
    /// a version from before the one running: nothing to put off until later
    pub older: bool,
    /// its facts, a name and a value each
    pub facts: Vec<(&'static str, String)>,
    /// what DOWNLOAD does; while it runs, how far it is; after a failure, why
    pub note: String,
    pub downloading: bool,
    /// its notes as GitHub has them (markdown), and the release they are of
    pub notes: String,
    pub tag: String,
}

/// What runs in the background.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Busy {
    Idle,
    Checking,
    /// a version: its bytes done of the total
    Downloading(Version, u64, u64),
}

/// The meter's updates: the settings, what the last look found, and what runs.
pub struct Ota {
    /// which versions are offered (Settings > Updates, kept in the settings)
    pub channel: Channel,
    /// look once after each start (Settings > Updates, kept in the settings)
    pub at_start: bool,
    /// what the last look found: every release with an update, the newest version first; `None` before one
    list: Option<Vec<Release>>,
    pub busy: Busy,
    /// the last look's failure, and the popup's download's
    pub error: Option<String>,
    failed: Option<String>,
    /// where the releases are asked for, and where a download lands
    pub api: String,
    pub dir: PathBuf,
    /// the person asked (Check now, a new channel): an answer of "nothing newer" is said too
    asked: bool,
    /// the start's look is done or given up
    started: bool,
    since: Instant,
    /// the popup waits for the screen to be free
    popup_due: bool,
    /// the version *Later* put off: neither it nor one before it pops up again this start
    later: Option<Version>,
    /// the popup's open tab
    pub tab: UpdateTab,
    tx: Sender<Event>,
    rx: Receiver<Event>,
}

impl Default for Ota {
    fn default() -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        Self {
            channel: Channel::Stable,
            at_start: true,
            list: None,
            busy: Busy::Idle,
            error: None,
            failed: None,
            api: ota::api(),
            dir: PathBuf::from(ota::DIR),
            asked: false,
            started: false,
            since: Instant::now(),
            popup_due: false,
            later: None,
            tab: UpdateTab::Update,
            tx,
            rx,
        }
    }
}

impl Ota {
    /// The release on offer: the channel's newest, when it is newer than the one running.
    pub fn release(&self) -> Option<&Release> {
        ota::newest(self.list.as_ref()?, self.channel, Version::running())
    }

    /// The stable versions to go back to, the newest first; `None` before a look.
    pub fn older(&self) -> Option<Vec<&Release>> {
        Some(ota::older(self.list.as_ref()?, Version::running()).collect())
    }

    /// The state in a few words, for the menu row and the scripts' `expect update`.
    pub fn status(&self) -> String {
        match (self.busy, self.release(), &self.error) {
            (Busy::Checking, ..) => "checking".into(),
            (Busy::Downloading(_, done, total), ..) => format!("downloading {}%", done * 100 / total.max(1)),
            (_, Some(r), _) => format!("{} available", r.version),
            (_, _, Some(e)) => short(e).into(),
            _ if self.list.is_some() => "up to date".into(),
            _ => "not checked".into(),
        }
    }
}

impl App {
    /// The release the update popup is about, while it is open.
    fn update_shown(&self) -> Option<&Release> {
        let version = self.overlays.iter().find_map(|o| match o {
            Overlay::Update(v) => Some(*v),
            _ => None,
        })?;
        self.ota.list.as_ref()?.iter().find(|r| r.version == version)
    }

    /// The day a release came out.
    pub fn released(&self, r: &Release) -> String {
        super::clock::parse_date(&r.date)
            .map_or(r.date.clone(), |(y, m, d)| super::clock::day_words(y, m, d, self.local().year))
    }

    /// What the update popup says of its release, while it is open: its title and kind, its facts - when it came out,
    /// how big it is, the version this meter has, the channel an offer came on - and its note.
    pub fn update_words(&self) -> Option<UpdateWords> {
        let o = &self.ota;
        let r = self.update_shown()?;
        let running = Version::running();
        let older = r.version < running;
        let kind = match r.version.stage {
            _ if older => "An older version",
            Stage::Stable => "A new release for this meter",
            Stage::Early(_) => "An early version for this meter",
        };
        let mut facts = vec![
            ("Released", self.released(r)),
            ("Size", super::bytes_text(r.gel.size)),
            ("This meter has", format!("OpenDM858 {running}")),
        ];
        let mut note = "DOWNLOAD fetches it and checks it; the meter asks before it installs.".to_string();
        if older {
            note.push_str(" Settings it does not know are lost.");
        } else {
            facts.push(("Channel", o.channel.name().to_string()));
        }
        if let Some(e) = &o.failed {
            note = format!("Download failed: {e}");
        }
        let downloading = if let Busy::Downloading(v, done, total) = o.busy {
            note = format!("Downloading {v}: {} of {}", super::bytes_text(done), super::bytes_text(total));
            true
        } else {
            false
        };
        Some(UpdateWords {
            title: format!("OpenDM858 {}", r.version),
            kind,
            older,
            facts,
            note,
            downloading,
            notes: r.notes.clone(),
            tag: r.tag.clone(),
        })
    }
}

/// A failure in the few words a menu row has room for.
fn short(e: &str) -> &'static str {
    if e.contains("clock") {
        "clock not set"
    } else if e.contains("connection") || e.contains("in time") {
        "no connection"
    } else if e.contains("too many") {
        "GitHub busy"
    } else {
        "failed"
    }
}

impl App {
    /// What the update threads finished, and the popup once the screen is free: every turn, scripts too.
    pub fn poll_ota(&mut self) {
        while let Ok(ev) = self.ota.rx.try_recv() {
            match ev {
                Event::Checked(got) => {
                    if self.ota.busy == Busy::Checking {
                        self.ota.busy = Busy::Idle;
                    }
                    let asked = std::mem::take(&mut self.ota.asked);
                    match got {
                        Ok(list) => self.ota_found(list, asked),
                        Err(e) => {
                            warn!("update check: {e}");
                            if asked {
                                self.toast = format!("Update check: {e}");
                            }
                            self.ota.error = Some(e);
                        }
                    }
                }
                Event::Progress(v, done, total) => self.ota.busy = Busy::Downloading(v, done, total),
                Event::Downloaded(v, got) => {
                    self.ota.busy = Busy::Idle;
                    match got {
                        Ok(path) => {
                            self.close_update();
                            self.ask_install(path, format!("OpenDM858 {v}"));
                        }
                        Err(e) => {
                            warn!("update download: {e}");
                            self.toast = format!("Update: {e}");
                            self.ota.failed = Some(e);
                        }
                    }
                }
            }
        }
        // the popup waits until nothing is open over the read-outs: never over a menu, the keyboard or a page
        if self.ota.popup_due && self.screen == Screen::Main && self.overlays.is_empty() {
            self.ota.popup_due = false;
            if let Some(v) = self.ota.release().map(|r| r.version) {
                self.open_update(v, UpdateTab::Update);
            }
        }
    }

    /// The popup about the release `v` of the list, on its `tab`.
    fn open_update(&mut self, v: Version, tab: UpdateTab) {
        self.close_update();
        self.ota.tab = tab;
        // (a failure from before it is no longer its news)
        self.ota.failed = None;
        self.push_overlay(Overlay::Update(v));
    }

    fn close_update(&mut self) {
        self.overlays.retain(|o| !matches!(o, Overlay::Update(_)));
    }

    /// What a look found: the popup for a newer release (unless *Later* put that one off), a word when nothing newer
    /// came of a look the person asked for.
    pub(crate) fn ota_found(&mut self, list: Vec<Release>, asked: bool) {
        self.ota.error = None;
        self.ota.list = Some(list);
        let offer = self.ota.release().map(|r| r.version);
        self.ota.popup_due = offer.is_some() && (asked || self.ota.later < offer);
        match offer {
            Some(v) => info!("update {v} available"),
            None if asked => {
                let (running, channel) = (Version::running(), self.ota.channel.name());
                self.toast = format!("Up to date: nothing newer than {running} on {channel}");
            }
            None => {}
        }
    }

    /// The live meter's look after its start: once, when the network has an address and the clock is set; given up
    /// after [`START_WAIT`] (Settings > Updates > Check now still works).
    pub fn start_ota_check(&mut self) {
        if !self.ota.at_start || self.ota.started || self.ota.busy != Busy::Idle {
            return;
        }
        let up = self.network.lan.up && !self.network.lan.ip.is_empty()
            || self.network.wlan.as_ref().is_some_and(|w| w.up && !w.ip.is_empty());
        if up && ota::clock_ok().is_ok() {
            self.ota.started = true;
            self.spawn_ota_check(false);
        } else if self.ota.since.elapsed() > START_WAIT {
            self.ota.started = true;
        }
    }

    /// No network for this app (a script's): Check now and Download say so instead of asking GitHub.
    pub fn ota_offline(&mut self) {
        self.ota.api.clear();
    }

    fn spawn_ota_check(&mut self, asked: bool) {
        if self.ota.api.is_empty() {
            self.ota.error = Some(OFFLINE.into());
            return;
        }
        self.ota.busy = Busy::Checking;
        self.ota.asked = asked;
        let (api, tx) = (self.ota.api.clone(), self.ota.tx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Event::Checked(ota::check(&api)));
        });
    }

    /// *Check now*, and a new channel: a look now.
    pub(super) fn update_check(&mut self) {
        if self.ota.busy == Busy::Idle {
            self.ota.started = true;
            self.spawn_ota_check(true);
        }
    }

    /// The page of older versions opens: a look, unless one has found them already.
    pub(super) fn update_list(&mut self) {
        if self.ota.list.is_none() && self.ota.busy == Busy::Idle {
            self.ota.started = true;
            self.spawn_ota_check(false);
        }
    }

    /// *Download*: the popup's release - without the popup the one on offer - into the download folder, checked, then
    /// the "Install this update?" question.
    pub(super) fn update_download(&mut self) {
        let Some(r) = self.update_shown().or_else(|| self.ota.release()).cloned() else { return };
        if matches!(self.ota.busy, Busy::Downloading(..)) {
            return;
        }
        if self.ota.api.is_empty() {
            self.ota.failed = Some(OFFLINE.into());
            return;
        }
        self.ota.failed = None;
        self.ota.busy = Busy::Downloading(r.version, 0, r.gel.size);
        let (dir, tx) = (self.ota.dir.clone(), self.ota.tx.clone());
        std::thread::spawn(move || {
            let mut last = 0u64;
            let got = ota::download(&r, &dir, &mut |done, total| {
                if done - last >= 256 * 1024 || done == total {
                    last = done;
                    let _ = tx.send(Event::Progress(r.version, done, total));
                }
            });
            let _ = tx.send(Event::Downloaded(r.version, got));
        });
    }

    /// *Later*, *Close* on an older version: the popup goes. Neither its version nor one before it pops up again until
    /// the next start.
    pub(super) fn update_later(&mut self) {
        self.ota.later = self.ota.later.max(self.update_shown().map(|r| r.version));
        self.close_update();
    }

    /// *What's new* (the curtain's Software pane, the settings' Updates): the popup about the release on offer, on its
    /// notes, over them.
    pub(super) fn update_notes(&mut self) {
        if let Some(v) = self.ota.release().map(|r| r.version) {
            self.open_update(v, UpdateTab::Notes);
        }
    }

    /// An older version tapped on its page: the popup about it.
    pub(super) fn update_show(&mut self, v: Version) {
        self.open_update(v, UpdateTab::Update);
    }
}

/// A block of the release's notes: a heading, a list's item or a paragraph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteKind {
    Heading,
    Item,
    Text,
}

/// The notes as the popup's What's new tab shows them: headings (`#` lines and lines that start bold), list items and
/// paragraphs - a paragraph's or an item's next lines joined, as markdown reads them - with the markdown's marks taken
/// out. The screen wraps them to its width (src/ui/layout.rs `note_layout`).
pub(crate) fn note_blocks(md: &str) -> Vec<(NoteKind, String)> {
    let mut blocks: Vec<(NoteKind, String)> = Vec::new();
    // (a blank line ends a paragraph or an item: the next line starts a block of its own)
    let mut open = false;
    for raw in md.lines() {
        let t = raw.trim();
        let item = t.strip_prefix("- ").or_else(|| t.strip_prefix("* "));
        if t.is_empty() {
            open = false;
        } else if t.starts_with('#') {
            blocks.push((NoteKind::Heading, t.trim_start_matches('#').trim().to_string()));
            open = false;
        } else if let Some(text) = item {
            blocks.push((NoteKind::Item, text.to_string()));
            open = true;
        } else if t.starts_with("**") {
            blocks.push((NoteKind::Heading, t.to_string()));
            open = false;
        } else if let Some(last) = blocks.last_mut().filter(|b| open && b.0 != NoteKind::Heading) {
            last.1.push(' ');
            last.1.push_str(t);
        } else {
            blocks.push((NoteKind::Text, t.to_string()));
            open = true;
        }
    }
    blocks.into_iter().map(|(k, t)| (k, plain(&t))).filter(|b| !b.1.trim().is_empty()).collect()
}

/// Markdown's marks out: bold, italics, code, and a link's address (its text stays). A list's `* ` is a `- ` by now.
fn plain(s: &str) -> String {
    let s = s.replace("**", "").replace("__", "").replace(['`', '*'], "");
    let mut out = String::with_capacity(s.len());
    let mut rest = s.as_str();
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        match after.find("](").and_then(|mid| after[mid..].find(')').map(|close| (mid, mid + close))) {
            Some((mid, close)) => {
                out.push_str(&rest[..open]);
                out.push_str(&after[..mid]);
                rest = &after[close + 1..];
            }
            None => {
                out.push_str(&rest[..=open]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Action, Page, SettingsSection};
    use sha2::Digest;
    use std::io::{Read, Write};

    /// A server on this machine answering every request with `body`.
    fn serve(body: Vec<u8>) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for mut s in l.incoming().flatten() {
                let _ = s.read(&mut [0u8; 4096]);
                let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = s.write_all(head.as_bytes()).and_then(|_| s.write_all(&body));
            }
        });
        format!("http://{addr}")
    }

    fn release(version: &str, url: &str, size: u64, sha256: [u8; 32]) -> Release {
        Release {
            version: Version::parse(version).unwrap(),
            tag: format!("v{version}"),
            name: format!("OpenDM858 {version}"),
            date: "2027-03-01".into(),
            notes: format!("# {version}"),
            gel: ota::Asset { url: url.into(), size, sha256 },
        }
    }

    /// A list with the one release 9.0.0, whose update nobody fetches.
    fn on_offer() -> Vec<Release> {
        vec![release("9.0.0", "https://example.com/x", 9_400_000, [0; 32])]
    }

    /// Polls `app` until `done` says so (the download runs on its own thread).
    fn until(app: &mut App, done: impl Fn(&App) -> bool) {
        for _ in 0..500 {
            app.poll_ota();
            if done(app) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("still {}", app.ota.status());
    }

    #[test]
    fn a_download_that_checks_out_asks_to_install_one_that_does_not_says_why() {
        let body = b"the bytes GitHub says the update has ".repeat(2000);
        let sha: [u8; 32] = sha2::Sha256::digest(&body).into();
        let url = format!("{}/OpenDM858Update.GEL", serve(body.clone()));
        let mut app = App::new();
        app.ota.dir = std::env::temp_dir().join(format!("opendm858-app-ota-{}", std::process::id()));
        app.ota.api = "http://127.0.0.1:9".into();
        app.ota_found(vec![release("9.0.0", &url, body.len() as u64, sha)], false);
        app.poll_ota();
        assert_eq!(app.overlay_words(), "update", "the popup, the screen being free");
        app.run(Action::UpdateDownload);
        assert!(app.ota.status().starts_with("downloading"));
        until(&mut app, |a| a.install_confirm().is_some());
        assert_eq!(app.install_confirm(), Some("OpenDM858 9.0.0"), "the version, not the file every release has");
        assert_eq!(app.overlay_words(), "confirm", "the popup gave way to the question");
        assert_eq!(app.pending_install.as_deref(), Some(app.ota.dir.join(ota::GEL).as_path()));
        app.run(Action::BrowseCancel);
        assert_eq!(app.overlay_words(), "none");
        assert_eq!(app.ota.status(), "9.0.0 available", "still on offer after Cancel");
        // another SHA-256: nothing to install, and the popup says why
        let mut wrong = sha;
        wrong[5] ^= 0x40;
        app.ota_found(vec![release("9.0.0", &url, body.len() as u64, wrong)], true);
        app.poll_ota();
        app.run(Action::UpdateDownload);
        until(&mut app, |a| a.ota.busy == Busy::Idle);
        assert_eq!(app.install_confirm(), None);
        let words = app.update_words().unwrap();
        assert!(words.note.contains("SHA-256") && !words.downloading, "{words:?}");
        assert!(!app.ota.dir.join(ota::GEL).exists());
        let _ = std::fs::remove_dir_all(&app.ota.dir);
    }

    #[test]
    fn the_popup_waits_for_a_free_screen_and_later_puts_it_off() {
        let mut app = App::new();
        app.run(Action::SettingsOpen(Page::section(SettingsSection::System)));
        app.ota_found(on_offer(), false);
        app.poll_ota();
        assert_eq!(app.overlay_words(), "settings:system", "not over the settings");
        app.run(Action::SettingsToggle);
        app.poll_ota();
        assert_eq!(app.overlay_words(), "update");
        app.run(Action::UpdateLater);
        assert_eq!(app.overlay_words(), "none");
        // found again (another look): put off; a look the person asked for shows it anyway
        app.ota_found(on_offer(), false);
        app.poll_ota();
        assert_eq!(app.overlay_words(), "none");
        app.ota_found(on_offer(), true);
        app.poll_ota();
        assert_eq!(app.overlay_words(), "update");
        // its tabs: the release, then what is new in it
        assert_eq!(app.ota.tab, UpdateTab::Update);
        app.run(Action::UpdateTab(UpdateTab::Notes));
        assert_eq!((app.ota.tab, app.overlay_words().as_str()), (UpdateTab::Notes, "update"));
        app.run(Action::UpdateLater);
        // What's new from the settings' Updates: the popup over them, on its notes; LATER back to them
        app.run(Action::SettingsOpen(Page::section(SettingsSection::Updates)));
        app.run(Action::UpdateTab(UpdateTab::Update));
        app.run(Action::UpdateNotes);
        assert_eq!((app.ota.tab, app.overlay_words().as_str()), (UpdateTab::Notes, "settings:updates update"));
        app.run(Action::UpdateLater);
        assert_eq!(app.overlay_words(), "settings:updates");
        // and from the curtain's Software pane, over the curtain
        app.run(Action::SettingsToggle);
        app.run(Action::CurtainToggle);
        app.run(Action::UpdateNotes);
        assert!(app.overlay_words().ends_with(" update"), "{}", app.overlay_words());
        app.run(Action::UpdateLater);
        assert!(app.curtain().is_some(), "the curtain stays");
    }

    #[test]
    fn the_popup_says_what_the_release_is() {
        let mut app = App::new();
        assert_eq!(app.update_words(), None, "nothing on offer");
        app.ota_found(on_offer(), false);
        app.poll_ota();
        let w = app.update_words().unwrap();
        assert_eq!((w.title.as_str(), w.kind, w.older), ("OpenDM858 9.0.0", "A new release for this meter", false));
        let names: Vec<_> = w.facts.iter().map(|f| f.0).collect();
        assert_eq!(names, ["Released", "Size", "This meter has", "Channel"]);
        assert_eq!(w.facts[1].1, "9.4 MB");
        assert_eq!(w.facts[3].1, "Stable");
        assert!(w.note.starts_with("DOWNLOAD fetches it"), "{}", w.note);
        // an early version of the next one, on its channel
        let mut list = on_offer();
        list.insert(0, release("9.1.0-early.2", "https://example.com/y", 1, [0; 32]));
        app.run(Action::UpdateLater);
        app.ota_found(list, false);
        app.poll_ota();
        assert_eq!(app.overlay_words(), "none", "Stable is offered 9.0.0 still, which Later put off");
        app.ota.channel = Channel::Early;
        app.run(Action::UpdateNotes);
        let w = app.update_words().unwrap();
        assert_eq!((w.title.as_str(), w.kind), ("OpenDM858 9.1.0-early.2", "An early version for this meter"));
        assert_eq!(w.facts[3].1, "Early");
    }

    #[test]
    fn an_older_version_is_picked_on_its_page_and_installed_like_an_update() {
        let body = b"an older version's update ".repeat(3000);
        let sha: [u8; 32] = sha2::Sha256::digest(&body).into();
        let url = format!("{}/OpenDM858Update.GEL", serve(body.clone()));
        let old = Version::parse("0.0.1").unwrap();
        let page = Page::sub(crate::app::settings::Sub::OlderVersions);
        let rows = |app: &App| -> Vec<(String, Option<Action>)> {
            let groups = crate::app::settings::groups(app, page);
            groups.into_iter().flat_map(|g| g.rows).map(|r| (r.name.clone(), r.kind.action())).collect()
        };
        let mut app = App::new();
        app.ota_offline();
        app.ota.dir = std::env::temp_dir().join(format!("opendm858-app-back-{}", std::process::id()));
        app.run(Action::SettingsOpen(page));
        assert_eq!(
            rows(&app),
            [("Check now".to_string(), Some(Action::UpdateCheck))],
            "no look has brought a list yet"
        );
        // the newest on offer as well: its popup waits for the settings to close, and the page has the older one only
        let mut list = on_offer();
        app.ota_found(list.clone(), false);
        assert_eq!(rows(&app), [("There is no older stable version".to_string(), None)]);
        list.push(release("0.0.1", &url, body.len() as u64, sha));
        list.push(release("0.0.1-early", "https://example.com/z", 1, [0; 32]));
        app.ota_found(list, false);
        assert_eq!(rows(&app), [("Version 0.0.1".to_string(), Some(Action::UpdateShow(old)))]);
        app.run(Action::UpdateShow(old));
        assert_eq!(app.overlay_words(), "settings:updates/older update");
        let w = app.update_words().unwrap();
        assert_eq!((w.title.as_str(), w.kind, w.older), ("OpenDM858 0.0.1", "An older version", true));
        assert!(!w.facts.iter().any(|f| f.0 == "Channel") && w.note.contains("Settings it does not know"), "{w:?}");
        // closing it puts nothing newer off
        app.run(Action::UpdateLater);
        assert_eq!(app.overlay_words(), "settings:updates/older");
        assert!(app.ota.later < Version::parse("9.0.0"));
        // DOWNLOAD fetches the version in the popup, not the one on offer, and the question names it
        app.ota.api = "http://127.0.0.1:9".into();
        app.run(Action::UpdateShow(old));
        app.run(Action::UpdateDownload);
        assert!(app.update_words().unwrap().note.starts_with("Downloading 0.0.1: "));
        until(&mut app, |a| a.install_confirm().is_some());
        assert_eq!(app.install_confirm(), Some("OpenDM858 0.0.1"));
        assert_eq!(std::fs::read(app.pending_install.as_deref().unwrap()).unwrap(), body);
        app.run(Action::BrowseCancel);
        assert_eq!(app.overlay_words(), "settings:updates/older");
        let _ = std::fs::remove_dir_all(&app.ota.dir);
    }

    /// A look and a download are two things: a look that fails is no failed download, and one under way keeps nobody
    /// from downloading a version of the last list, nor does its answer end that download.
    #[test]
    fn a_look_does_not_get_in_the_way_of_a_download() {
        let mut app = App::new();
        app.ota.api = "http://127.0.0.1:9".into();
        app.ota.dir = std::env::temp_dir().join(format!("opendm858-ota-look-{}", std::process::id()));
        // (nobody listens at its address)
        let list = || vec![release("9.0.0", "http://127.0.0.1:9/x", 9_400_000, [0; 32])];
        app.ota_found(list(), true);
        app.poll_ota();
        app.ota.busy = Busy::Checking;
        app.ota.tx.send(Event::Checked(Err("no connection".into()))).unwrap();
        app.poll_ota();
        assert!(app.update_words().unwrap().note.starts_with("DOWNLOAD fetches it"), "{:?}", app.update_words());
        app.ota.busy = Busy::Checking;
        app.update_download();
        assert!(app.update_words().unwrap().downloading);
        app.ota.tx.send(Event::Checked(Ok(list()))).unwrap();
        while app.ota.failed.is_none() {
            assert!(matches!(app.ota.busy, Busy::Downloading(..)), "{:?}", app.ota.busy);
            std::thread::sleep(Duration::from_millis(1));
            app.poll_ota();
        }
        assert!(app.update_words().unwrap().note.starts_with("Download failed: "));
        let _ = std::fs::remove_dir_all(&app.ota.dir);
    }

    #[test]
    fn the_settings_keep_the_channel_and_the_look_after_a_start() {
        let path = std::env::temp_dir().join(format!("opendm858-ota-state-{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut app = App::new();
        app.state_file = Some(path.clone());
        app.ota_offline();
        app.run(Action::UpdateChannelSet(Channel::Early));
        app.run(Action::UpdateAtStartToggle);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("update_channel=early\nupdate_check=off\n"), "{text}");
        let mut back = App::new();
        back.state_file = Some(path.clone());
        back.restore_saved_state();
        assert_eq!((back.ota.channel, back.ota.at_start), (Channel::Early, false));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn notes_lose_their_marks_and_come_as_blocks() {
        let md = "# OpenDM858 0.0.6\n\nRelease **notes** with a *few*\n[link](https://example.com/x).\n\n\
                  ## What's new\n\n\
                  **The display** (someone)\n- a long item that goes on\n  onto a second line here\n- short\n\nA last word.\n\n\n";
        let blocks = note_blocks(md);
        let b = |k: NoteKind, t: &str| (k, t.to_string());
        assert_eq!(
            blocks,
            [
                b(NoteKind::Heading, "OpenDM858 0.0.6"),
                b(NoteKind::Text, "Release notes with a few link."),
                b(NoteKind::Heading, "What's new"),
                b(NoteKind::Heading, "The display (someone)"),
                b(NoteKind::Item, "a long item that goes on onto a second line here"),
                b(NoteKind::Item, "short"),
                b(NoteKind::Text, "A last word."),
            ]
        );
        assert_eq!(plain("[a](b) and [c] and [d](e"), "a and [c] and [d](e");
    }
}
