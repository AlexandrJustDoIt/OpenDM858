// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! Installing an update from the USB stick, the file browser, and the default-boot flag.

use std::io::Read;
use std::path::{Path, PathBuf};

use super::boot::{self, BootDisk, OUR_LOADER};
use super::{App, Overlay};

/// Install an update package the user picked: a GEL (the stock updater's gzip tar) or a boot image, with the loader
/// of its release (in the GEL, or next to the image); see `install_package_on`.
pub(super) fn install_package(pkg: &Path) -> Result<String, String> {
    install_package_on(&BootDisk::meter(), pkg, Path::new("/tmp/opendm858-update"))
}

/// Install an update on the meter `d`, unpacking a package in `tmp`: the loader of its release first (kept in the
/// meter, and at sector 16 when ours is there: `boot::take_update_loader`), then the image into the recovery slot.
/// A GEL holds the image as tools/opendm858-boot.img, next to the loader; a bare image takes the loader next to it.
pub(super) fn install_package_on(d: &BootDisk, pkg: &Path, tmp: &Path) -> Result<String, String> {
    let name = pkg.to_string_lossy().to_lowercase();
    let (img, loader) = if name.ends_with(".img") {
        let next_to = pkg.with_file_name(OUR_LOADER);
        (pkg.to_path_buf(), next_to.is_file().then_some(next_to))
    } else {
        let _ = std::fs::remove_dir_all(tmp);
        std::fs::create_dir_all(tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
        let status = std::process::Command::new("tar")
            .args(["-xzf"])
            .arg(pkg)
            .args(["-C"])
            .arg(tmp)
            .status()
            .map_err(|e| format!("tar: {e}"))?;
        if !status.success() {
            return Err(format!("{}: unpack failed", pkg.display()));
        }
        let img = find_file(tmp, &|p| p.extension().is_some_and(|x| x == "img")).ok_or("no boot image in the package")?;
        (img, find_file(tmp, &|p| p.file_name().is_some_and(|n| n == OUR_LOADER)))
    };
    let mut head = vec![0u8; 64];
    std::fs::File::open(&img)
        .and_then(|mut f| f.read_exact(&mut head))
        .map_err(|e| format!("{}: {e}", img.display()))?;
    if &head[..8] != b"ANDROID!" {
        return Err(format!("{}: not a boot image", img.display()));
    }
    let loader = match &loader {
        Some(p) => Some(std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?),
        None => None,
    };
    // an image without its loader goes in only if the loader at sector 16 boots it: one whose addresses are outside
    // what our loader takes needs the loader of its release
    if loader.is_none() && boot::ours_at_sector_16(d) && !boot::falcon_takes(&head) {
        return Err(format!(
            "{}: the loader at sector 16 does not boot this image - put the {OUR_LOADER} of its release next to it",
            img.display()
        ));
    }
    let new_loader = match &loader {
        Some(l) => boot::take_update_loader(d, l)?,
        None => false,
    };
    let msg = install_update_from(d, &img)?;
    Ok(if new_loader { format!("{msg}, new loader") } else { msg })
}

/// The first file under `dir` that `want` takes.
fn find_file(dir: &Path, want: &dyn Fn(&Path) -> bool) -> Option<PathBuf> {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).ok()?.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if want(&p) {
                return Some(p);
            }
        }
    }
    None
}

/// The size of the recovery slot: a file standing in for it in the tests, the block device's sysfs size on the meter.
fn slot_size(p10: &Path) -> u64 {
    if let Ok(m) = std::fs::metadata(p10) {
        if m.is_file() {
            return m.len();
        }
    }
    let name = p10.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    std::fs::read_to_string(format!("/sys/class/block/{name}/size"))
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .map(|sectors| sectors * 512)
        .unwrap_or(32 * 1024 * 1024)
}

/// The image into the recovery slot, after keeping the slot's content in the meter: `boot::write_recovery`, which
/// never leaves a half-written image that boots, and puts the slot back as it was when a write fails.
pub(super) fn install_update_from(d: &BootDisk, img: &Path) -> Result<String, String> {
    let data = std::fs::read(img).map_err(|e| format!("{}: {e}", img.display()))?;
    if !data.starts_with(b"ANDROID!") {
        return Err(format!("{}: not a boot image", img.display()));
    }
    let len = data.len() as u64;
    // the slot must fit the image: 32 MiB on the stock table
    let slot = slot_size(&d.recovery);
    if len > slot {
        return Err(format!("image {len} bytes does not fit the {slot}-byte slot"));
    }
    let mut old = Vec::with_capacity(slot as usize);
    std::fs::File::open(&d.recovery)
        .and_then(|f| f.take(slot).read_to_end(&mut old))
        .map_err(|e| format!("{}: {e}", d.recovery.display()))?;
    // the slot's previous content, kept in the meter (one file, overwritten each time): next to the update it sat on
    // the USB stick looking exactly like an update, and picking it "installed" the old system back
    let bak = d.keep.join("opendm858-p10-backup.img");
    let _ = boot::keep_file(&bak, &old);
    boot::write_recovery(d, &data, &old)?;
    Ok(format!("Update installed: {} ({} bytes, backup {})", img.display(), len, bak.display()))
}

/// The block device of a partition: /dev/mmcblk0pN on our devtmpfs, the Android /dev/block
/// link on the stock.
pub(super) fn blkdev(part: &str) -> String {
    let plain = format!("/dev/mmcblk0{part}");
    if std::path::Path::new(&plain).exists() {
        plain
    } else {
        format!("/dev/block/mmcblk0{part}")
    }
}

impl App {
    /// Bring up the USB stick if the system has not mounted it, and open the first root
    /// that has something in it.
    pub(super) fn browse_open(&mut self) {
        self.close_install_confirm();
        // the browser is the USB stick - the internal UDISK backups are not update files
        let Some(root) = usb_roots().into_iter().next() else {
            self.toast = "USB stick not found".to_string();
            self.browse_dir.clear();
            self.browse_entries.clear();
            return;
        };
        self.browse_dir = root.display().to_string();
        self.browse_reload();
    }

    pub(super) fn browse_reload(&mut self) {
        let mut ents: Vec<(String, bool)> = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&self.browse_dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with('.') {
                    continue;
                }
                ents.push((name, e.path().is_dir()));
            }
        }
        ents.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.to_lowercase().cmp(&b.0.to_lowercase())));
        ents.truncate(14);
        self.browse_entries = ents;
    }

    pub(super) fn browse_up(&mut self) {
        let p = std::path::Path::new(&self.browse_dir);
        if let Some(parent) = p.parent() {
            self.browse_dir = parent.display().to_string();
            self.browse_reload();
        }
    }

    pub(super) fn browse_pick(&mut self, i: usize) {
        let Some((name, is_dir)) = self.browse_entries.get(i).cloned() else {
            return;
        };
        let path = std::path::Path::new(&self.browse_dir).join(&name);
        if is_dir {
            self.browse_dir = path.display().to_string();
            self.browse_reload();
            return;
        }
        match update_file_kind(&name) {
            Ok(()) => self.push_overlay(Overlay::InstallConfirm(name)),
            Err(e) => self.toast = e,
        }
    }

    /// Installs the update at `path` now - the web page's upload with its explicit confirmation (the page asked, and
    /// so did `dm858-update`): the same install and refusals as the file browser's, without the question on the
    /// screen. Never on a PC.
    pub fn install_now(&mut self, path: &std::path::Path) -> Result<String, String> {
        if self.front.is_sim() {
            return Err("an update installs on the meter only, not with the simulated front end".into());
        }
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        update_file_kind(&name)?;
        let r = install_package(path);
        self.toast = match &r {
            Ok(m) => format!("{m} - reboot to start it"),
            Err(e) => format!("Update: {e}"),
        };
        r
    }

    /// An install request with a full path - over the network (Remote UI's upload, the command FIFO) or from a
    /// script's `install` command. The same "Install this update?" question as the file browser, and the same
    /// refusals; the file lives outside the browser, so the path is kept until the question is answered.
    pub fn install_from(&mut self, path: &str) -> Result<(), String> {
        let p = std::path::Path::new(path);
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .ok_or_else(|| format!("{path}: no file name"))?;
        if !p.is_file() {
            return Err(format!("{path}: no such file"));
        }
        update_file_kind(&name)?;
        self.pending_install = Some(p.to_path_buf());
        self.push_overlay(Overlay::InstallConfirm(name));
        Ok(())
    }
}

/// What may be installed, by a file's name: the update files, never the backups that sit next to them (picking a
/// backup would install the old system back - the report of an update that changed nothing).
fn update_file_kind(name: &str) -> Result<(), String> {
    let lower = name.to_lowercase();
    if lower.contains("backup") || lower.contains("stock-loader") || lower.starts_with("dm858-") {
        return Err(format!("{name}: this is a backup, not an update"));
    }
    if lower.ends_with(".gel") || lower.ends_with(".img") || lower.ends_with(".tar.gz") {
        Ok(())
    } else {
        Err(format!("{name}: not an update file"))
    }
}

/// The USB sticks with something on them: mounted at /mnt/usb if the system has not mounted one, then the places the
/// stock Android mounts them.
pub(super) fn usb_roots() -> Vec<std::path::PathBuf> {
    let _ = std::process::Command::new("mkdir").args(["-p", "/mnt/usb"]).status();
    for dev in ["/dev/sda1", "/dev/sda", "/dev/sdb1", "/dev/sdc1"] {
        let _ = std::process::Command::new("mount").args(["-t", "vfat", dev, "/mnt/usb"]).status();
    }
    let has_files = |p: &std::path::Path| p.is_dir() && std::fs::read_dir(p).is_ok_and(|mut d| d.next().is_some());
    let mut roots = Vec::new();
    if has_files(std::path::Path::new("/mnt/usb")) {
        roots.push("/mnt/usb".into());
    }
    for pat in ["/media", "/mnt/media_rw"] {
        if let Ok(rd) = std::fs::read_dir(pat) {
            roots.extend(rd.flatten().map(|e| e.path()).filter(|p| has_files(p)));
        }
    }
    roots
}
