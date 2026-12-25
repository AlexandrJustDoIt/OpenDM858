// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Updates over the network, the app's side (the releases and the downloads are `crate::ota`): one look after each
//! start once the network and the clock are up, *Check now*, the popup when a newer release is found - the release on
//! one tab, its notes on the other - and the download that ends in the usual "Install this update?" question.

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

/// What the update popup says of the release on offer (ui/overlays.slint `UpdatePopup`).
#[derive(Clone, Debug, PartialEq)]
pub struct UpdateWords {
    /// "OpenDM858 9.0.0", and what it is: a release, a release candidate, a beta
    pub title: String,
    pub kind: &'static str,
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
    /// bytes done of the total
    Downloading(u64, u64),
}

/// The meter's updates: the settings, what the last look found, and what runs.
pub struct Ota {
    /// which releases are offered (Settings > Updates, kept in the settings)
    pub channel: Channel,
    /// look once after each start (Settings > Updates, kept in the settings)
    pub at_start: bool,
    /// what the last look found: `None` before one, `Some(None)` nothing newer
    pub found: Option<Option<Release>>,
    pub busy: Busy,
    /// the last look's or download's failure
    pub error: Option<String>,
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
    /// the version *Later* put off: not popped up again this start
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
            found: None,
            busy: Busy::Idle,
            error: None,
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
    /// The release on offer.
    pub fn release(&self) -> Option<&Release> {
        self.found.as_ref().and_then(Option::as_ref)
    }

    /// The state in a few words, for the menu row and the scripts' `expect update`.
    pub fn status(&self) -> String {
        match (self.busy, &self.found, &self.error) {
            (Busy::Checking, ..) => "checking".into(),
            (Busy::Downloading(done, total), ..) => format!("downloading {}%", done * 100 / total.max(1)),
            (_, Some(Some(r)), _) => format!("{} available", r.version),
            (_, _, Some(e)) => short(e).into(),
            (_, Some(None), None) => "up to date".into(),
            (_, None, None) => "not checked".into(),
        }
    }
}

impl App {
    /// What the update popup says of the release on offer: its title and kind, its facts - when it came out, how big
    /// it is, the version this meter has, the channel it came on - and its note.
    pub fn update_words(&self) -> Option<UpdateWords> {
        let o = &self.ota;
        let r = o.release()?;
        let kind = match r.version.stage {
            Stage::Final => "A new release for this meter",
            Stage::Rc => "A release candidate for this meter",
            Stage::Beta => "A beta for this meter",
        };
        let released = super::clock::parse_date(&r.date)
            .map_or(r.date.clone(), |(y, m, d)| super::clock::day_words(y, m, d, self.local().year));
        let channel = if o.channel == Channel::Rc { "RC".to_string() } else { o.channel.name().to_string() };
        let (note, downloading) = match (o.busy, &o.error) {
            (Busy::Downloading(done, total), _) => {
                (format!("Downloading {} of {}", super::bytes_text(done), super::bytes_text(total)), true)
            }
            (_, Some(e)) => (format!("Download failed: {e}"), false),
            _ => ("DOWNLOAD fetches it and checks it; the meter asks before it installs.".into(), false),
        };
        Some(UpdateWords {
            title: format!("OpenDM858 {}", r.version),
            kind,
            facts: vec![
                ("Released", released),
                ("Size", super::bytes_text(r.gel.size)),
                ("This meter has", format!("OpenDM858 {}", Version::running())),
                ("Channel", channel),
            ],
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
                    self.ota.busy = Busy::Idle;
                    let asked = std::mem::take(&mut self.ota.asked);
                    match got {
                        Ok(found) => self.ota_found(found, asked),
                        Err(e) => {
                            warn!("update check: {e}");
                            if asked {
                                self.toast = format!("Update check: {e}");
                            }
                            self.ota.error = Some(e);
                        }
                    }
                }
                Event::Progress(done, total) => self.ota.busy = Busy::Downloading(done, total),
                Event::Downloaded(got) => {
                    self.ota.busy = Busy::Idle;
                    match got {
                        Ok(path) => {
                            self.overlays.retain(|o| !matches!(o, Overlay::UpdateFound));
                            if let Err(e) = self.install_from(&path.to_string_lossy()) {
                                self.toast = format!("Update: {e}");
                            }
                        }
                        Err(e) => {
                            warn!("update download: {e}");
                            self.toast = format!("Update: {e}");
                            self.ota.error = Some(e);
                        }
                    }
                }
            }
        }
        // the popup waits until nothing is open over the read-outs: never over a menu, the keyboard or a page
        if self.ota.popup_due && self.screen == Screen::Main && self.overlays.is_empty() {
            self.ota.popup_due = false;
            self.ota.tab = UpdateTab::Update;
            self.push_overlay(Overlay::UpdateFound);
        }
    }

    /// What a look found: the popup for a newer release (unless *Later* put that one off), a word when nothing newer
    /// came of a look the person asked for.
    pub(crate) fn ota_found(&mut self, found: Option<Release>, asked: bool) {
        self.ota.error = None;
        match &found {
            Some(r) => {
                info!("update {} available ({})", r.version, r.tag);
                self.ota.popup_due = asked || self.ota.later != Some(r.version);
            }
            None if asked => {
                self.toast = format!("Up to date: {} is the newest on {}", Version::running(), self.ota.channel.name());
            }
            None => {}
        }
        self.ota.found = Some(found);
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
        let (channel, running) = (self.ota.channel, Version::running());
        std::thread::spawn(move || {
            let _ = tx.send(Event::Checked(ota::check(&api, channel, running)));
        });
    }

    /// *Check now*, and a new channel: a look now.
    pub(super) fn update_check(&mut self) {
        if self.ota.busy == Busy::Idle {
            self.ota.started = true;
            self.spawn_ota_check(true);
        }
    }

    /// *Download*: the release on offer into the download folder, checked, then the "Install this update?" question.
    pub(super) fn update_download(&mut self) {
        let Some(r) = self.ota.release().cloned() else { return };
        if self.ota.busy != Busy::Idle {
            return;
        }
        if self.ota.api.is_empty() {
            self.ota.error = Some(OFFLINE.into());
            return;
        }
        self.ota.error = None;
        self.ota.busy = Busy::Downloading(0, r.gel.size);
        let (dir, tx) = (self.ota.dir.clone(), self.ota.tx.clone());
        std::thread::spawn(move || {
            let mut last = 0u64;
            let got = ota::download(&r, &dir, &mut |done, total| {
                if done - last >= 256 * 1024 || done == total {
                    last = done;
                    let _ = tx.send(Event::Progress(done, total));
                }
            });
            let _ = tx.send(Event::Downloaded(got));
        });
    }

    /// *Later*: the popup goes, and this version does not pop up again until the next start.
    pub(super) fn update_later(&mut self) {
        self.overlays.retain(|o| !matches!(o, Overlay::UpdateFound));
        self.ota.later = self.ota.release().map(|r| r.version);
    }

    /// *What's new* (the curtain's Software pane, the settings' Updates): the popup on its notes, over them.
    pub(super) fn update_notes(&mut self) {
        if self.ota.release().is_none() {
            return;
        }
        self.ota.tab = UpdateTab::Notes;
        if !self.overlays.iter().any(|o| matches!(o, Overlay::UpdateFound)) {
            self.push_overlay(Overlay::UpdateFound);
        }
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

    fn release(url: String, size: u64, sha256: [u8; 32]) -> Release {
        Release {
            version: Version::parse("v9.0.0").unwrap(),
            tag: "v9.0.0".into(),
            name: "OpenDM858 9.0.0".into(),
            date: "2027-03-01".into(),
            notes: "# 9.0.0".into(),
            gel: ota::Asset { url, size, sha256 },
        }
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
        app.ota_found(Some(release(url.clone(), body.len() as u64, sha)), false);
        app.poll_ota();
        assert_eq!(app.overlay_words(), "update", "the popup, the screen being free");
        app.run(Action::UpdateDownload);
        assert!(app.ota.status().starts_with("downloading"));
        until(&mut app, |a| a.install_confirm().is_some());
        assert_eq!(app.install_confirm(), Some(ota::GEL));
        assert_eq!(app.overlay_words(), "confirm", "the popup gave way to the question");
        assert_eq!(app.pending_install.as_deref(), Some(app.ota.dir.join(ota::GEL).as_path()));
        app.run(Action::BrowseCancel);
        assert_eq!(app.overlay_words(), "none");
        assert_eq!(app.ota.status(), "9.0.0 available", "still on offer after Cancel");
        // another SHA-256: nothing to install, and the popup says why
        let mut wrong = sha;
        wrong[5] ^= 0x40;
        app.ota_found(Some(release(url, body.len() as u64, wrong)), true);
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
        app.ota_found(Some(release("https://example.com/x".into(), 1, [0; 32])), false);
        app.poll_ota();
        assert_eq!(app.overlay_words(), "settings:system", "not over the settings");
        app.run(Action::SettingsToggle);
        app.poll_ota();
        assert_eq!(app.overlay_words(), "update");
        app.run(Action::UpdateLater);
        assert_eq!(app.overlay_words(), "none");
        // found again (another look): put off; a look the person asked for shows it anyway
        app.ota_found(Some(release("https://example.com/x".into(), 1, [0; 32])), false);
        app.poll_ota();
        assert_eq!(app.overlay_words(), "none");
        app.ota_found(Some(release("https://example.com/x".into(), 1, [0; 32])), true);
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
        app.ota_found(Some(release("https://example.com/x".into(), 9_400_000, [0; 32])), false);
        let w = app.update_words().unwrap();
        assert_eq!((w.title.as_str(), w.kind), ("OpenDM858 9.0.0", "A new release for this meter"));
        let names: Vec<_> = w.facts.iter().map(|f| f.0).collect();
        assert_eq!(names, ["Released", "Size", "This meter has", "Channel"]);
        assert_eq!(w.facts[1].1, "9.4 MB");
        assert_eq!(w.facts[3].1, "Stable");
        assert!(w.note.starts_with("DOWNLOAD fetches it"), "{}", w.note);
    }

    #[test]
    fn the_settings_keep_the_channel_and_the_look_after_a_start() {
        let path = std::env::temp_dir().join(format!("opendm858-ota-state-{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut app = App::new();
        app.state_file = Some(path.clone());
        app.ota_offline();
        app.run(Action::UpdateChannelSet(Channel::Beta));
        app.run(Action::UpdateAtStartToggle);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("update_channel=beta\nupdate_check=off\n"), "{text}");
        let mut back = App::new();
        back.state_file = Some(path.clone());
        back.restore_saved_state();
        assert_eq!((back.ota.channel, back.ota.at_start), (Channel::Beta, false));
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
