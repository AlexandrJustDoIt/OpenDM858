// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! Installing an update from the USB stick, the file browser, and the default-boot flag.

use super::{App, Overlay};

/// Install an update package the user picked: a boot image directly, or a GEL (the stock
/// updater's gzip tar) with the image inside.
pub(super) fn install_package(pkg: &std::path::Path) -> Result<String, String> {
    let p10 = blkdev("p10");
    if pkg.extension().is_some_and(|x| x == "img") {
        return install_update_from(pkg, &p10);
    }
    // unpack the package (the stock updater's gzip tar) and use the image inside it
    let tmp = std::path::PathBuf::from("/tmp/opendm858-update");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| format!("{e}"))?;
    let status = std::process::Command::new("tar")
        .args(["-xzf"])
        .arg(pkg)
        .args(["-C"])
        .arg(&tmp)
        .status()
        .map_err(|e| format!("tar: {e}"))?;
    if !status.success() {
        return Err(format!("{}: unpack failed", pkg.display()));
    }
    let img = walk_img(&tmp).ok_or("no boot image in the package")?;
    install_update_from(&img, &p10)
}

pub(super) fn walk_img(dir: &std::path::Path) -> Option<std::path::PathBuf> {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let ok = std::fs::read_dir(&d).ok()?;
        for e in ok.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "img") {
                return Some(p);
            }
        }
    }
    None
}

pub(super) fn install_update_from(img: &std::path::Path, p10: &str) -> Result<String, String> {
    use std::io::{Read, Write};
    let mut f = std::fs::File::open(img).map_err(|e| format!("{}: {e}", img.display()))?;
    let mut magic = [0u8; 8];
    f.read_exact(&mut magic).map_err(|e| format!("{}: {e}", img.display()))?;
    if &magic != b"ANDROID!" {
        return Err(format!("{}: not a boot image", img.display()));
    }
    let len = f.metadata().map_err(|e| format!("{e}"))?.len();
    // the slot must fit the image: 32 MiB on the stock table
    let slot = std::fs::read_to_string("/sys/class/block/mmcblk0p10/size")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .map(|sectors| sectors * 512)
        .unwrap_or(32 * 1024 * 1024);
    if len > slot {
        return Err(format!("image {len} bytes does not fit the {slot}-byte slot"));
    }
    // keep the slot's previous content inside the meter (one file, overwritten each time):
    // next to the update it sat on the USB stick looking exactly like an update, and picking
    // it "installed" the old system back
    let _ = std::fs::create_dir_all("/data/opendm858");
    let bak = std::path::PathBuf::from("/data/opendm858/opendm858-p10-backup.img");
    if let (Ok(mut src), Ok(mut dst)) = (
        std::fs::File::open(p10),
        std::fs::File::create(&bak),
    ) {
        std::io::copy(&mut src, &mut dst).ok();
    }
    let data = std::fs::read(img).map_err(|e| format!("{}: {e}", img.display()))?;
    let mut dev = std::fs::OpenOptions::new()
        .write(true)
        .open(p10)
        .map_err(|e| format!("{p10}: {e}"))?;
    dev.write_all(&data).map_err(|e| format!("{p10}: {e}"))?;
    dev.sync_all().ok();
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
