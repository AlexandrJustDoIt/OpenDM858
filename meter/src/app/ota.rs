// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Updates over the network, the app's side (the releases and the downloads are `crate::ota`): one look after each
//! start once the network and the clock are up, *Check now*, the popup when a newer release is found, its notes, and
//! the download that ends in the usual "Install this update?" question.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use crate::ota::{self, Channel, Event, Release, Stage, Version};

use super::{App, MenuPage, Overlay, Screen};

/// What Check now and Download say in an app without network (a script's).
const OFFLINE: &str = "no network in a script";

/// How long after the start the look waits for a network and a set clock before it gives up (until *Check now*).
const START_WAIT: Duration = Duration::from_secs(600);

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
    /// which releases are offered (System > Updates, kept in the settings)
    pub channel: Channel,
    /// look once after each start (System > Updates, kept in the settings)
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
    /// where the notes page goes back to
    notes_from: NotesFrom,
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
            notes_from: NotesFrom::Menu,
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

    /// The popup's lines: the release, its kind, size and date and the version running, and the download's progress
    /// or failure.
    pub fn popup_text(&self) -> (String, String, String) {
        let Some(r) = self.release() else { return Default::default() };
        let kind = match r.version.stage {
            Stage::Final => "Release",
            Stage::Rc => "Release candidate",
            Stage::Beta => "Beta",
        };
        let mb = |b: u64| b as f64 / 1e6;
        let detail = format!("{kind} - {:.1} MB - {} - this meter has {}", mb(r.gel.size), r.date, Version::running());
        let progress = match (self.busy, &self.error) {
            (Busy::Downloading(done, total), _) => format!("Downloading {:.1} of {:.1} MB", mb(done), mb(total)),
            (_, Some(e)) => format!("Download failed: {e}"),
            _ => String::new(),
        };
        (format!("OpenDM858 {} is available", r.version), detail, progress)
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
                            eprintln!("opendm858: update check: {e}");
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
                            eprintln!("opendm858: update download: {e}");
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
            self.push_overlay(Overlay::UpdateFound);
        }
    }

    /// What a look found: the popup for a newer release (unless *Later* put that one off), a word when nothing newer
    /// came of a look the person asked for.
    pub(crate) fn ota_found(&mut self, found: Option<Release>, asked: bool) {
        self.ota.error = None;
        match &found {
            Some(r) => {
                eprintln!("opendm858: update {} available ({})", r.version, r.tag);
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
    /// after [`START_WAIT`] (System > Updates > Check now still works).
    pub fn start_ota_check(&mut self) {
        if !self.ota.at_start || self.ota.started || self.ota.busy != Busy::Idle {
            return;
        }
        let up = self.lan_state.up && !self.lan_state.ip.is_empty()
            || self.wlan_state.as_ref().is_some_and(|w| w.up && !w.ip.is_empty());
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

    /// *What's new*: the release's notes, from the popup, the curtain's Software pane or System > Updates.
    pub(super) fn update_notes(&mut self) {
        if self.ota.release().is_none() {
            return;
        }
        self.ota.notes_from = if self.overlays.iter().any(|o| matches!(o, Overlay::UpdateFound)) {
            NotesFrom::Popup
        } else if self.curtain().is_some() {
            NotesFrom::Curtain
        } else {
            NotesFrom::Menu
        };
        self.close_overlays();
        self.screen = Screen::Notes;
    }

    /// Back from the notes: to where they were asked for.
    pub(super) fn notes_back(&mut self) {
        self.screen = Screen::Main;
        match self.ota.notes_from {
            NotesFrom::Popup => self.push_overlay(Overlay::UpdateFound),
            NotesFrom::Curtain => {
                self.open_curtain();
                self.set_curtain_pane(Some(super::Pane::Software));
            }
            NotesFrom::Menu => {
                for p in [MenuPage::Root, MenuPage::System, MenuPage::Updates] {
                    self.push_overlay(Overlay::Menu(p));
                }
            }
        }
    }
}

/// Where the release's notes were asked for: the way back from them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NotesFrom {
    Popup,
    Curtain,
    Menu,
}

/// The notes as the What's new page shows them: headings (`#` lines and lines that start bold), list items and
/// paragraphs - a paragraph's or an item's next lines joined, as markdown reads them, so the text flows to the page's
/// width - the markdown's marks taken out, wrapped at `width` characters (an item's next lines indented), one blank
/// line between blocks. Each line: whether it is a heading, and its text.
pub(crate) fn note_lines(md: &str, width: usize) -> Vec<(bool, String)> {
    #[derive(Clone, Copy, PartialEq)]
    enum Block {
        Heading,
        Item,
        Text,
        Gap,
    }
    let mut blocks: Vec<(Block, String)> = Vec::new();
    for raw in md.lines() {
        let t = raw.trim();
        let item = t.strip_prefix("- ").or_else(|| t.strip_prefix("* "));
        if t.is_empty() {
            if blocks.last().is_some_and(|b| b.0 != Block::Gap) {
                blocks.push((Block::Gap, String::new()));
            }
        } else if t.starts_with('#') {
            blocks.push((Block::Heading, t.trim_start_matches('#').trim().to_string()));
        } else if let Some(text) = item {
            blocks.push((Block::Item, text.to_string()));
        } else if t.starts_with("**") {
            blocks.push((Block::Heading, t.to_string()));
        } else if let Some(last) = blocks.last_mut().filter(|b| matches!(b.0, Block::Item | Block::Text)) {
            last.1.push(' ');
            last.1.push_str(t);
        } else {
            blocks.push((Block::Text, t.to_string()));
        }
    }
    let mut out: Vec<(bool, String)> = Vec::new();
    for (kind, text) in blocks {
        match kind {
            Block::Gap => out.push((false, String::new())),
            Block::Heading => out.extend(wrap(&plain(&text), width).into_iter().map(|l| (true, l))),
            Block::Text => out.extend(wrap(&plain(&text), width).into_iter().map(|l| (false, l))),
            Block::Item => {
                let lines = wrap(&plain(&text), width.saturating_sub(2).max(10));
                let mark = |i: usize| if i == 0 { "-" } else { " " };
                out.extend(lines.into_iter().enumerate().map(|(i, l)| (false, format!("{} {l}", mark(i)))));
            }
        }
    }
    while out.last().is_some_and(|l| l.1.is_empty()) {
        out.pop();
    }
    out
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

/// Words into lines of at most `width` characters (a longer word on a line of its own).
fn wrap(s: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in s.split_whitespace() {
        let line = lines.last_mut().expect("one line at least");
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > width {
            lines.push(word.to_string());
        } else {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Action;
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
        assert!(app.ota.popup_text().2.contains("SHA-256"), "{:?}", app.ota.popup_text());
        assert!(!app.ota.dir.join(ota::GEL).exists());
        let _ = std::fs::remove_dir_all(&app.ota.dir);
    }

    #[test]
    fn the_popup_waits_for_a_free_screen_and_later_puts_it_off() {
        let mut app = App::new();
        app.run(Action::MenuOpen(MenuPage::System));
        app.ota_found(Some(release("https://example.com/x".into(), 1, [0; 32])), false);
        app.poll_ota();
        assert_eq!(app.overlay_words(), "menu:system", "not over a menu");
        app.run(Action::MenuToggle);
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
        // What's new and back
        app.run(Action::UpdateNotes);
        assert_eq!((app.screen, app.overlay_words().as_str()), (Screen::Notes, "none"));
        app.run(Action::NotesBack);
        assert_eq!((app.screen, app.overlay_words().as_str()), (Screen::Main, "update"));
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
    fn notes_lose_their_marks_and_wrap() {
        let md = "# OpenDM858 0.0.6\n\nRelease **notes** with a *few*\n[link](https://example.com/x).\n\n\
                  ## What's new\n\n\
                  **The display** (someone)\n- a long item that has to wrap\n  onto a second line here\n- short\n\n\n";
        let lines = note_lines(md, 30);
        assert_eq!(lines[0], (true, "OpenDM858 0.0.6".to_string()));
        assert_eq!(lines[1], (false, String::new()));
        assert_eq!(lines[2].1, "Release notes with a few link.", "a paragraph's lines joined");
        assert_eq!(lines.last().unwrap().1, "- short", "an item ends at the next one");
        assert!(lines.iter().any(|l| *l == (true, "What's new".to_string())));
        assert!(lines.iter().any(|l| *l == (true, "The display (someone)".to_string())));
        let item: Vec<_> = lines.iter().skip_while(|l| !l.1.starts_with("- a long")).take(2).collect();
        assert!(item[0].1.chars().count() <= 30 && item[1].1.starts_with("  "), "{item:?}");
        assert!(!lines.last().unwrap().1.is_empty(), "no blank line at the end");
        assert_eq!(plain("[a](b) and [c] and [d](e"), "a and [c] and [d](e");
    }
}
