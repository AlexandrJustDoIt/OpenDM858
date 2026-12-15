// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The USB stick's files as Settings > USB stick > Files shows them: a folder's own folders by name, then its files
//! newest first, each opening - a folder into it, a file to a page of its own with its size and time, RENAME, DELETE,
//! and INSTALL for an update. The whole stick but what is hidden (a dot first) and the system's own folders. Every
//! path stays under the stick's root: a name is one entry of a folder, never a path. A folder is read when the page
//! opens on it, after a change, and every two seconds while it shows; deleting runs on a worker of its own (a folder
//! of screenshots on a slow stick takes its time).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::files::Done;
use super::settings::{Page, Sub};
use super::{clock, App, Pane, Severity};

/// An entry of a folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub dir: bool,
    /// a file's bytes
    pub size: u64,
    /// when it was last written
    pub modified: Option<SystemTime>,
    /// a folder's entries (those the page shows), counted up to [`COUNT_MAX`]
    pub count: usize,
}

/// What a folder's count stops at.
pub const COUNT_MAX: usize = 1000;
/// The entries a folder's page lists: past them a line says how many more.
pub const LIST_MAX: usize = 300;
/// How often a folder on show is read again.
const READ_EVERY: Duration = Duration::from_secs(2);

/// The Files page's place: the folder open (under the stick's root), the file whose page is open, and the folder's
/// entries as last read with how many it had in all.
#[derive(Clone, Debug, Default)]
pub struct FilesView {
    pub dir: PathBuf,
    pub file: Option<String>,
    pub list: Vec<Entry>,
    pub total: usize,
    read_at: Option<Instant>,
    /// why the folder could not be read
    pub error: Option<String>,
    /// a delete under way: its name
    pub deleting: Option<String>,
}

/// Hidden: a dot first (and with it macOS's `._` twins), and the folders a stick's system keeps.
pub fn hidden(name: &str) -> bool {
    name.starts_with('.')
        || name.eq_ignore_ascii_case("System Volume Information")
        || name.eq_ignore_ascii_case("$RECYCLE.BIN")
}

/// The folder's entries in the page's order - its folders by name, then its files newest first - at most
/// [`LIST_MAX`], and how many there were.
pub fn list(dir: &Path) -> std::io::Result<(Vec<Entry>, usize)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir)?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if hidden(&name) {
            continue;
        }
        let Ok(meta) = e.metadata() else { continue };
        let dir = meta.is_dir();
        out.push(Entry {
            count: if dir { count(&e.path()) } else { 0 },
            size: if dir { 0 } else { meta.len() },
            modified: meta.modified().ok(),
            dir,
            name,
        });
    }
    out.sort_by(|a, b| {
        b.dir.cmp(&a.dir).then_with(|| {
            if a.dir {
                a.name.to_lowercase().cmp(&b.name.to_lowercase())
            } else {
                b.modified.cmp(&a.modified).then_with(|| a.name.cmp(&b.name))
            }
        })
    });
    let total = out.len();
    out.truncate(LIST_MAX);
    Ok((out, total))
}

/// The entries a folder shows, up to [`COUNT_MAX`].
fn count(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .map_or(0, |rd| rd.flatten().filter(|e| !hidden(&e.file_name().to_string_lossy())).take(COUNT_MAX).count())
}

/// Everything under a folder down to its last folder, hidden or not (what deleting it takes along), up to
/// [`COUNT_MAX`].
pub fn deep_count(dir: &Path) -> usize {
    let mut n = 0;
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            n += 1;
            if n >= COUNT_MAX {
                return n;
            }
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                todo.push(e.path());
            }
        }
    }
    n
}

/// A name as one entry of a folder: none, one with a slash, `.` and `..`, and one longer than a FAT name are refused,
/// with why.
pub fn check_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("type a name".into());
    }
    if name.contains('/') || name.contains('\0') {
        return Err("a name has no slash".into());
    }
    if name == "." || name == ".." {
        return Err("not a name of its own".into());
    }
    if name.len() > 255 {
        return Err("at most 255 characters".into());
    }
    Ok(())
}

/// `name` in `dir`, where that stays under `root`.
pub fn child(root: &Path, dir: &Path, name: &str) -> Option<PathBuf> {
    check_name(name).ok()?;
    let p = dir.join(name);
    p.starts_with(root).then_some(p)
}

/// `12 items`, `1 item`; a count that stopped: `1000 items or more`.
pub fn count_text(n: usize) -> String {
    let more = if n >= COUNT_MAX { " or more" } else { "" };
    format!("{n} item{}{more}", if n == 1 { "" } else { "s" })
}

/// A file's size as a person reads it: `512 bytes`, `1.2 kB`, `2.4 MB`, `1.06 GB`.
pub fn bytes_text(b: u64) -> String {
    match b {
        0..=999 => format!("{b} byte{}", if b == 1 { "" } else { "s" }),
        1_000..=999_999 => format!("{:.1} kB", b as f64 / 1e3),
        1_000_000..=999_999_999 => format!("{:.1} MB", b as f64 / 1e6),
        _ => format!("{:.2} GB", b as f64 / 1e9),
    }
}

/// When, as a person says it on the meter's own clock: `today at 14:05`, `yesterday at 09:30`, `12 December at
/// 17:12`, and with the year when it is another one's.
pub fn when_text(t: SystemTime, now_unix: i64, offset_min: i32) -> String {
    let s = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let (at, now) = (clock::Civil::local(s, offset_min), clock::Civil::local(now_unix, offset_min));
    let day = |c: &clock::Civil| clock::Civil { hour: 0, minute: 0, second: 0, ..*c }.unix_s(offset_min);
    let days = (day(&now) - day(&at)).div_euclid(86_400);
    let hm = at.hour_minute();
    match days {
        0 => format!("today at {hm}"),
        1 => format!("yesterday at {hm}"),
        _ if at.year == now.year => format!("{} {} at {hm}", at.day, at.month_name()),
        _ => format!("{} {} {} at {hm}", at.day, at.month_name(), at.year),
    }
}

/// An update file the meter installs (`update::update_file_kind`'s judgement).
pub fn is_update(name: &str) -> bool {
    super::update::update_file_kind(name).is_ok()
}

impl App {
    /// A page's title on the settings' rail: the folder open (Files at the stick's root), or the file.
    pub fn page_title(&self, sub: Sub) -> String {
        let v = &self.files_view;
        match sub {
            Sub::File => v.file.clone().unwrap_or_else(|| sub.name()),
            Sub::Files if Some(&v.dir) != self.files_root().as_ref() => {
                v.dir.file_name().map_or_else(|| sub.name(), |n| n.to_string_lossy().into_owned())
            }
            _ => sub.name(),
        }
    }

    /// The stick's root while one is in.
    pub fn files_root(&self) -> Option<PathBuf> {
        self.stick().map(|s| s.root)
    }

    /// Opens Settings > USB stick > Files at the stick's root (the curtain's FILES, the section's Files, the update
    /// section's BROWSE).
    pub(super) fn files_open(&mut self) {
        let root = self.files_root().unwrap_or_default();
        self.files_view = FilesView { dir: root, ..FilesView::default() };
        self.files_read();
        self.close_curtain();
        self.open_settings(Page::sub(Sub::Files));
    }

    /// Reads the folder open again (`force`: now, else when two seconds have gone by while it shows).
    pub(super) fn files_refresh(&mut self, force: bool) {
        let shows = matches!(self.settings_page().and_then(|p| p.sub), Some(Sub::Files | Sub::File));
        if shows && (force || self.files_view.read_at.is_none_or(|t| t.elapsed() >= READ_EVERY)) {
            self.files_read();
        }
    }

    fn files_read(&mut self) {
        let root = self.stick().map(|s| s.root);
        let v = &mut self.files_view;
        v.read_at = Some(Instant::now());
        // the stick went, or the folder did: back to what there is
        let Some(root) = root else {
            (v.list, v.total, v.error) = (Vec::new(), 0, None);
            return;
        };
        if !v.dir.starts_with(&root) || !v.dir.is_dir() {
            v.dir = root;
            v.file = None;
        }
        match list(&v.dir) {
            Ok((l, n)) => (v.list, v.total, v.error) = (l, n, None),
            Err(e) => (v.list, v.total, v.error) = (Vec::new(), 0, Some(e.to_string())),
        }
        if v.file.as_ref().is_some_and(|f| !v.list.iter().any(|e| &e.name == f && !e.dir)) {
            v.file = None;
        }
    }

    /// An entry of the folder: a folder opens, a file's page does.
    pub(super) fn files_enter(&mut self, i: usize) {
        let Some(e) = self.files_view.list.get(i).cloned() else { return };
        if e.dir {
            let Some(root) = self.files_root() else { return };
            if let Some(p) = child(&root, &self.files_view.dir, &e.name) {
                self.files_view.dir = p;
                self.files_view.file = None;
                self.armed = None;
                self.files_read();
                self.open_settings(Page::sub(Sub::Files));
            }
        } else {
            self.files_view.file = Some(e.name);
            self.armed = None;
            self.open_settings(Page::sub(Sub::File));
        }
    }

    /// BACK on the Files pages: from a file's page to its folder, from a folder to the one it is in; `false` at the
    /// stick's root (BACK goes on to the section).
    pub(super) fn files_back(&mut self) -> bool {
        self.armed = None;
        if self.files_view.file.take().is_some() {
            self.open_settings(Page::sub(Sub::Files));
            return true;
        }
        let Some(root) = self.files_root() else { return false };
        if self.files_view.dir == root || !self.files_view.dir.starts_with(&root) {
            return false;
        }
        if let Some(up) = self.files_view.dir.parent() {
            self.files_view.dir = up.to_path_buf();
        }
        self.files_read();
        self.open_settings(Page::sub(Sub::Files));
        true
    }

    /// What RENAME and DELETE act on: the file whose page is open, else the folder open (never the stick's root).
    pub fn files_target(&self) -> Option<PathBuf> {
        let root = self.files_root()?;
        let v = &self.files_view;
        match &v.file {
            Some(f) => child(&root, &v.dir, f),
            None => (v.dir != root && v.dir.starts_with(&root)).then(|| v.dir.clone()),
        }
    }

    /// RENAME's new name for the file or the folder: refused with why when it is no name, or one its folder has
    /// already (FAT does not tell capitals apart).
    pub(super) fn files_rename(&mut self, name: &str) -> Result<(), String> {
        let name = name.trim();
        check_name(name)?;
        let target = self.files_target().ok_or("no file or folder to rename")?;
        let parent = target.parent().ok_or("no folder")?.to_path_buf();
        let was = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if name == was {
            return Ok(());
        }
        let taken = std::fs::read_dir(&parent).map_err(|e| e.to_string())?.flatten().any(|e| {
            e.file_name().to_string_lossy().eq_ignore_ascii_case(name)
                && !e.file_name().to_string_lossy().eq_ignore_ascii_case(&was)
        });
        if taken {
            return Err(format!("{name} is in this folder already"));
        }
        let new = child(&self.files_root().ok_or("no USB stick")?, &parent, name).ok_or("not a name")?;
        std::fs::rename(&target, &new).map_err(|e| format!("Not renamed: {e}"))?;
        if self.files_view.file.is_some() {
            self.files_view.file = Some(name.to_string());
        } else {
            self.files_view.dir = new;
        }
        self.files_read();
        self.toast = format!("Renamed: {name}");
        Ok(())
    }

    /// DELETE's second tap: the file or the folder goes (a folder with what is in it), on a worker; the page goes
    /// back to the folder it was in. Refused while the log that is being written is in it.
    pub(super) fn files_delete(&mut self) -> Result<(), String> {
        let target = self.files_target().ok_or("no file or folder to delete")?;
        if self.log_path().is_some_and(|p| p.starts_with(&target)) {
            return Err("The log that is running is written there: stop it first".into());
        }
        let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let dir = target.is_dir();
        // the page leaves what goes: a file's page for its folder, a folder for the one it is in
        if self.files_view.file.take().is_none() {
            if let Some(up) = target.parent() {
                self.files_view.dir = up.to_path_buf();
            }
        }
        self.files_view.deleting = Some(name.clone());
        self.open_settings(Page::sub(Sub::Files));
        let tx = self.files_tx();
        std::thread::Builder::new()
            .name("delete".into())
            .spawn(move || {
                let r = if dir { std::fs::remove_dir_all(&target) } else { std::fs::remove_file(&target) };
                let _ =
                    tx.send(Done::Deleted(r.map(|()| name.clone()).map_err(|e| format!("Not deleted: {name}: {e}"))));
            })
            .map_err(|e| e.to_string())?;
        self.files_worker_started();
        Ok(())
    }

    /// A delete is done: said, and the folder read again.
    pub(super) fn files_deleted(&mut self, r: Result<String, String>) {
        self.files_view.deleting = None;
        match r {
            Ok(name) => self.toast = format!("Deleted: {name}"),
            Err(e) => self.note(Severity::Error, e, Some(Pane::Usb)),
        }
        self.files_refresh(true);
    }

    /// INSTALL on an update file's page: the question every install asks first ("Install this update?").
    pub(super) fn files_install(&mut self) -> Result<(), String> {
        let target = self.files_target().filter(|p| p.is_file()).ok_or("no update file")?;
        let path = target.to_string_lossy().into_owned();
        self.install_from(&path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stick(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("opendm858-files-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("OpenDM858/logs")).unwrap();
        std::fs::create_dir_all(d.join("photos")).unwrap();
        std::fs::create_dir_all(d.join(".Trashes")).unwrap();
        std::fs::create_dir_all(d.join("System Volume Information")).unwrap();
        d
    }

    fn write(p: &Path, bytes: usize, ago_s: u64) {
        std::fs::write(p, vec![0u8; bytes]).unwrap();
        let t = SystemTime::now() - Duration::from_secs(ago_s);
        std::fs::File::options().write(true).open(p).unwrap().set_modified(t).unwrap();
    }

    #[test]
    fn a_folder_lists_its_folders_by_name_then_its_files_newest_first() {
        let d = stick("order");
        write(&d.join("notes.txt"), 1204, 3000);
        write(&d.join("OpenDM858Update.GEL"), 9_876_543, 60);
        write(&d.join("._notes.txt"), 10, 1);
        let (l, n) = list(&d).unwrap();
        let names: Vec<_> = l.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            ["OpenDM858", "photos", "OpenDM858Update.GEL", "notes.txt"],
            "the hidden and the system's left out"
        );
        assert_eq!(n, 4);
        assert_eq!(l[0].count, 1, "OpenDM858 holds logs");
        assert!(is_update("OpenDM858Update.GEL") && !is_update("notes.txt"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_name_is_one_entry_and_never_a_path() {
        let root = Path::new("/mnt/usb");
        assert!(check_name("a b.csv").is_ok());
        for bad in ["", "  ", "a/b", "..", "."] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
        assert_eq!(child(root, &root.join("x"), "y"), Some(root.join("x/y")));
        assert_eq!(child(root, root, "../etc"), None);
        assert_eq!(child(root, Path::new("/etc"), "passwd"), None, "a folder outside the stick");
    }

    #[test]
    fn sizes_counts_and_times_in_words() {
        assert_eq!(bytes_text(1), "1 byte");
        assert_eq!(bytes_text(1204), "1.2 kB");
        assert_eq!(bytes_text(9_876_543), "9.9 MB");
        assert_eq!(bytes_text(1_060_000_000), "1.06 GB");
        assert_eq!(count_text(1), "1 item");
        assert_eq!(count_text(COUNT_MAX), "1000 items or more");
        // 2026-12-15 14:05 UTC, and the times before it, on a UTC clock
        let now = 1_797_343_500;
        let at = |s: i64| UNIX_EPOCH + Duration::from_secs(s as u64);
        assert_eq!(
            when_text(at(now - 600), now, 0),
            format!("today at {}", clock::Civil::local(now - 600, 0).hour_minute())
        );
        assert!(when_text(at(now - 86_400), now, 0).starts_with("yesterday at "));
        assert!(when_text(at(now - 3 * 86_400), now, 0).contains(" December at "));
        assert!(when_text(at(now - 400 * 86_400), now, 0).contains(" 2025 at "));
    }
}
