// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! Installing an update from the USB stick, the file browser, and the default-boot flag.

use super::{App, Overlay};

/// Installs the OpenDM858 update found on the UDISK volume into the recovery slot (p10). The
/// running system lives in RAM (FEL boot or the recovery slot loaded by the stock loader), so
/// writing the slot while running is safe; its previous content is backed up next to the update
/// first. The update is a boot image (mkbootimg.py's output) named `opendm858-update.img`, or a
/// package (`opendm858-update.GEL`, the stock updater's gzip tar) that holds one.
pub(super) fn install_update() -> Result<String, String> {
    let p10 = blkdev("p10");
    let dirs = ["/udisk", "/mnt/udisk", "/data/media/sdcard", "/tmp"];
    let mut pkg: Option<std::path::PathBuf> = None;
    for d in dirs {
        let p = std::path::Path::new(d).join("opendm858-update.img");
        if p.is_file() {
            return install_update_from(&p, &p10);
        }
        for name in [
            "OpenDM858Update.GEL",
            "opendm858-update.GEL",
            "opendm858-update.gel",
            "opendm858-update.tar.gz",
        ] {
            let p = std::path::Path::new(d).join(name);
            if p.is_file() {
                pkg = Some(p);
                break;
            }
        }
        if pkg.is_some() {
            break;
        }
    }
    let pkg = pkg.ok_or_else(|| "no OpenDM858Update.GEL (or opendm858-update.img) on the UDISK volume".to_string())?;
    install_package(&pkg)
}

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
        .arg(&pkg)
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

/// The persistent default-boot flag (docs/dm858-boot.md). On: every power-on boots OpenDM858 -
/// the stock loader's normal path fails its image check (the magic of the stock boot image in p6
/// becomes "OPEN858!") and falls through to the recovery slot where OpenDM858 lives, and the
/// misc partition carries the boot-recovery command for the loader that reads it (the OOS switch
/// trick). Off: "ANDROID!" goes back and misc is cleared, so a normal boot gives the stock
/// system again. Both partitions are written directly; nothing else of the stock is touched.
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
        let _ = std::process::Command::new("mkdir").args(["-p", "/mnt/usb"]).status();
        for dev in ["/dev/sda1", "/dev/sda", "/dev/sdb1", "/dev/sdc1"] {
            let _ = std::process::Command::new("mount").args(["-t", "vfat", dev, "/mnt/usb"]).status();
        }
        // the browser is the USB stick: the block-device mounts first, and only a stick
        // that is actually there - the internal UDISK backups are not update files
        let mut roots: Vec<String> = Vec::new();
        if std::path::Path::new("/mnt/usb").is_dir()
            && std::fs::read_dir("/mnt/usb").map(|mut d| d.next().is_some()).unwrap_or(false)
        {
            roots.push("/mnt/usb".to_string());
        }
        for pat in ["/media", "/mnt/media_rw"] {
            if let Ok(rd) = std::fs::read_dir(pat) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.is_dir() && std::fs::read_dir(&p).map(|mut d| d.next().is_some()).unwrap_or(false) {
                        roots.push(p.display().to_string());
                    }
                }
            }
        }
        if roots.is_empty() {
            self.toast = "USB stick not found".to_string();
            self.browse_dir.clear();
            self.browse_entries.clear();
            return;
        }
        self.browse_dir = roots[0].clone();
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
        let lower = name.to_lowercase();
        let is_backup = lower.contains("backup") || lower.contains("stock-loader") || lower.starts_with("dm858-");
        if is_backup {
            self.toast = format!("{name}: this is a backup, not an update");
        } else if lower.ends_with(".gel") || lower.ends_with(".img") || lower.ends_with(".tar.gz") {
            self.push_overlay(Overlay::InstallConfirm(name));
        } else {
            self.toast = format!("{name}: not an update file");
        }
    }
}

/// What the flag in misc says right now: the GEL install and `default us` set it, so on the
/// first boot after an install the menu must show OpenDM858, not the saved default of Stock.
pub(super) fn boot_default_from_hardware() -> bool {
    std::fs::read(blkdev("p9"))
        .map(|b| b.len() >= 14 && &b[..14] == b"boot-recovery")
        .unwrap_or(false)
}

pub(super) fn set_boot_default(on: bool) -> Result<(), String> {
    use std::io::{Seek, SeekFrom, Write};
    fn write_at(path: &str, off: u64, bytes: &[u8]) -> Result<(), String> {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .map_err(|e| format!("{path}: {e}"))?;
        f.seek(SeekFrom::Start(off)).map_err(|e| format!("{path}: {e}"))?;
        f.write_all(bytes).map_err(|e| format!("{path}: {e}"))?;
        f.sync_all().ok();
        Ok(())
    }
    let misc = blkdev("p9");
    let boot = blkdev("p6");
    // The loader swap: our falcon loader boots the recovery slot unconditionally, so the
    // misc/p6 flag alone cannot bring the stock back - sector 16 must hold the stock loader
    // again (and vice versa: `default us` puts ours back from the kept copy).
    let disk = blkdev("");
    fn write_file_at(path: &str, off: u64, data: &[u8]) -> Result<(), String> {
        use std::io::{Seek, SeekFrom, Write};
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .map_err(|e| format!("{path}: {e}"))?;
        f.seek(SeekFrom::Start(off)).map_err(|e| format!("{path}: {e}"))?;
        f.write_all(data).map_err(|e| format!("{path}: {e}"))?;
        f.sync_all().ok();
        Ok(())
    }
    if on {
        // both candidate command offsets: the AOSP field at 0 and the 16 KiB one some stock
        // loaders read (OOS's Rockchip loader did)
        write_at(&misc, 0, b"boot-recovery")?;
        write_at(&misc, 16 * 1024, b"boot-recovery")?;
        write_at(&boot, 0, b"OPEN858!")?;
        let ub = std::fs::read("/data/opendm858/u-boot-sunxi-with-spl.bin")
            .map_err(|_| "no /data/opendm858/u-boot-sunxi-with-spl.bin (loader install keeps one)".to_string())?;
        if ub.len() < 12 || &ub[4..12] != b"eGON.BT0" {
            return Err("the kept U-Boot is not a sunxi SPL image".into());
        }
        write_file_at(&disk, 8 * 1024, &ub)
    } else {
        write_at(&boot, 0, b"ANDROID!")?;
        write_at(&misc, 0, &[0u8; 512])?;
        write_at(&misc, 16 * 1024, &[0u8; 512])?;
        // the stock loader goes back to user-area sector 16 from its backup
        let mut bak: Option<Vec<u8>> = None;
        for p in [
            "/data/media/sdcard/dm858-stock-loader-latest.img",
            "/data/media/sdcard/opendm858-stock-loader.img",
            "/data/opendm858/dm858-stock-loader-latest.img",
        ] {
            if let Ok(v) = std::fs::read(p) {
                bak = Some(v);
                break;
            }
        }
        let bak = bak.ok_or("no stock loader backup (loader restore FILE)")?;
        write_file_at(&disk, 0, &bak)
    }
}
