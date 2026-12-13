// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The boot choice: which system the meter starts at power-on, and switching it (System > Boot Default).
//!
//! Two things decide it (docs/dm858-boot.md):
//! - the loader at user-area sector 16 (8 KiB), which the R40's boot ROM starts. The stock loader (Allwinner's
//!   boot0) reads the flags below and boots the stock system (p6) or the recovery slot (p10, OpenDM858); our falcon
//!   loader (a mainline U-Boot SPL) boots the recovery slot whatever the flags say;
//! - the flags the stock loader reads: the boot-recovery command in misc (p9, at 0 and at 16 KiB) and the magic of
//!   the stock boot image in p6 ("ANDROID!", or "OPEN858!" so the loader's normal path fails and falls through to
//!   the recovery slot).
//!
//! So with our loader in place the stock comes back only with the stock loader, from a backup: the first 4 MiB of
//! the user area as they were before. A backup is written back only from sector 16 on - the partition table (the
//! MBR in sector 0, the 13 extended records in sectors 1-13) stays as it is, whatever the file holds there. Before
//! our loader replaces the stock one, a copy of the stock one is kept in the meter. Everything a switch needs is
//! checked before anything is written, so a refused switch leaves the meter as it was; and each switch writes in
//! the order that leaves a meter that boots one system or the other if it stops half way.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use super::update::blkdev;

/// Where the boot ROM loads the loader from: user-area sector 16.
const LOADER_AT: usize = 8 * 1024;
/// A loader backup: the first 4 MiB of the user area, what the installs save.
const BACKUP_LEN: usize = 4 * 1024 * 1024;
/// The copy of the stock loader kept in the meter, and the name the GEL install gives it on the stick.
pub const STOCK_LOADER: &str = "opendm858-stock-loader.img";
/// The name emmc-install.sh gives its stock loader backups.
const STOCK_LOADER_LATEST: &str = "dm858-stock-loader-latest.img";
/// While an update replaces our loader: a copy of the one it replaces, kept until the new one reads back right.
const LOADER_BEFORE_UPDATE: &str = "opendm858-loader-before-update.bin";
/// The copy of our loader the installs keep in the meter, and the name of the loader in an update.
pub const OUR_LOADER: &str = "u-boot-sunxi-with-spl.bin";

/// A loader, by what its first bytes say and whether the boot ROM would start it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Loader {
    /// Ours: a mainline U-Boot SPL ("eGON.BT0" at 4, "SPL" at 0x14).
    Ours,
    /// Another sunxi loader: the stock boot0 ("eGON.BT0" at 4, its header's length at 0x14).
    Stock,
    /// A loader's header, but the boot ROM's checksum fails: a write that stopped half way, or a damaged file. The
    /// boot ROM skips it and, finding nothing else, waits on USB (FEL).
    Broken,
}

/// The loader `b` starts with, if any. `b` holds the whole loader: the check covers all of it.
fn loader_in(b: &[u8]) -> Option<Loader> {
    if b.len() < 0x18 || &b[4..12] != b"eGON.BT0" {
        return None;
    }
    if !egon_ok(b) {
        return Some(Loader::Broken);
    }
    Some(if &b[0x14..0x17] == b"SPL" { Loader::Ours } else { Loader::Stock })
}

/// The longest loader the check reads: the stock boot0 is 32 KiB, our SPL 24 KiB.
const LOADER_MAX: usize = 64 * 1024;

/// The boot ROM's own check of a loader (eGON): its length (at 0x10, in bytes) of 32-bit words, with the checksum
/// field (at 0xc) counted as 0x5F0A6C39, adds up to that checksum. emmc-install.sh does the same.
fn egon_ok(b: &[u8]) -> bool {
    let word = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let (sum, len) = (word(0xc), word(0x10) as usize);
    if !(0x200..=LOADER_MAX).contains(&len) || !len.is_multiple_of(512) || len > b.len() {
        return false;
    }
    (0..len).step_by(4).fold(0u32, |t, i| t.wrapping_add(if i == 0xc { 0x5F0A_6C39 } else { word(i) })) == sum
}

/// What our falcon loader accepts in an image header (kernel/sunxi/uboot/dm858-falcon.h, which check-layout.sh holds
/// these to): each part 4 KiB aligned, inside the RAM the boot may use and apart from the others, the zImage below
/// 0x48000000. An image outside them needs the loader of its own release.
const RAM_LO: u32 = 0x4000_0000;
const RAM_HI: u32 = 0x4A00_0000;
const ZIMAGE_HI: u32 = 0x4800_0000;

/// Whether the loader at sector 16, if it is ours, boots the image whose header is `h` (at least 40 bytes).
pub(super) fn falcon_takes(h: &[u8]) -> bool {
    if h.len() < 40 || &h[..8] != b"ANDROID!" {
        return false;
    }
    let word = |i: usize| u32::from_le_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]) as u64;
    let page = match word(36) {
        0 => 2048,
        p => p,
    };
    if !(512..=16384).contains(&page) || !page.is_power_of_two() {
        return false;
    }
    let pad = |n: u64| n.div_ceil(page) * page;
    let (kernel, klen) = (word(12), pad(word(8)));
    let (ramdisk, rlen) = (word(20), pad(word(16)));
    let (dtb, dlen) = (word(28), pad(word(24)));
    let inside = |at: u64, len: u64, hi: u32| len > 0 && at.is_multiple_of(4096) && at >= RAM_LO as u64 && at + len <= hi as u64;
    let apart = |a: u64, an: u64, b: u64, bn: u64| a + an <= b || b + bn <= a;
    inside(kernel, klen, ZIMAGE_HI)
        && inside(ramdisk, rlen, RAM_HI)
        && inside(dtb, dlen, RAM_HI)
        && apart(kernel, klen, ramdisk, rlen)
        && apart(kernel, klen, dtb, dlen)
        && apart(ramdisk, rlen, dtb, dlen)
}

/// Where the boot choice lives: the eMMC's user area (its loader), the stock boot image (p6), misc (p9), the recovery
/// slot (p10) with OpenDM858, the folder in the meter that keeps the two loaders, and the folder earlier versions put a
/// stock loader backup in.
pub(super) struct BootDisk {
    pub disk: PathBuf,
    pub boot: PathBuf,
    pub misc: PathBuf,
    pub recovery: PathBuf,
    pub keep: PathBuf,
    pub udisk: PathBuf,
}

impl BootDisk {
    /// The meter's own.
    pub fn meter() -> Self {
        Self {
            disk: blkdev("").into(),
            boot: blkdev("p6").into(),
            misc: blkdev("p9").into(),
            recovery: blkdev("p10").into(),
            keep: "/data/opendm858".into(),
            udisk: "/data/media/sdcard".into(),
        }
    }
}

/// What the meter boots at power-on: OpenDM858 (`true`) when our loader is at sector 16, or when the flags send the
/// stock loader to the recovery slot; the stock otherwise. A meter that cannot be read boots the stock, as far as the
/// menu knows.
pub(super) fn boots_opendm858(d: &BootDisk) -> bool {
    loader_on(&d.disk).ok().flatten() == Some(Loader::Ours)
        || read_at(&d.misc, 0, 13).is_ok_and(|b| b == b"boot-recovery")
        || read_at(&d.boot, 0, 8).is_ok_and(|b| b == b"OPEN858!")
}

/// Whether our loader is at sector 16, whole.
pub(super) fn ours_at_sector_16(d: &BootDisk) -> bool {
    loader_on(&d.disk).ok().flatten() == Some(Loader::Ours)
}

/// Makes the meter boot OpenDM858 (`on`) or the stock at power-on; says what it did, for the toast. `sticks` mounts
/// and lists the USB sticks; it is asked only when the stock loader has to come from one.
pub(super) fn switch(d: &BootDisk, on: bool, sticks: &dyn Fn() -> Vec<PathBuf>) -> Result<String, String> {
    let now = loader_on(&d.disk)?;
    // the flags are written in place: p6 must hold the stock boot image
    let magic = read_at(&d.boot, 0, 8).map_err(|e| format!("{}: {e}", d.boot.display()))?;
    if magic != b"ANDROID!" && magic != b"OPEN858!" {
        return Err(format!("{} holds no stock boot image", d.boot.display()));
    }
    if on {
        to_opendm858(d, now)
    } else {
        to_stock(d, now, sticks)
    }
}

/// Our loader from its kept copy, after the flags; and before it replaces the stock loader, a copy of that in the
/// meter. Stopped half way, the stock loader boots OpenDM858 by the flags.
///
/// A meter that keeps no loader of ours (OpenDM858 went into the recovery slot only, the stock loader stays) gets the
/// misc command alone: the stock loader then boots the recovery slot, and the stock loader, its boot image and the
/// stock system stay exactly as they are.
fn to_opendm858(d: &BootDisk, now: Option<Loader>) -> Result<String, String> {
    let path = d.keep.join(OUR_LOADER);
    let ours = match std::fs::read(&path) {
        Ok(ours) => ours,
        Err(_) if now == Some(Loader::Stock) => {
            write_at(&d.misc, 0, b"boot-recovery")?;
            write_at(&d.misc, 16 * 1024, b"boot-recovery")?;
            return Ok("OpenDM858 (by the stock loader)".into());
        }
        Err(_) => return Err(format!("no {} (the install keeps one)", path.display())),
    };
    if loader_in(&ours) != Some(Loader::Ours) {
        return Err(format!("{}: not the OpenDM858 loader", path.display()));
    }
    if now == Some(Loader::Stock) {
        keep_stock_loader(d)?;
    }
    set_flags(d, true)?;
    if read_at(&d.disk, LOADER_AT as u64, ours.len()).ok().as_deref() != Some(&ours[..]) {
        write_at(&d.disk, LOADER_AT as u64, &ours)?;
    }
    Ok("OpenDM858".into())
}

/// With our loader at sector 16, or one the boot ROM would refuse: the stock loader from a backup, then the flags.
/// Stopped half way, the stock loader boots OpenDM858 by the flags. With the stock loader there already: the flags
/// alone.
fn to_stock(d: &BootDisk, now: Option<Loader>, sticks: &dyn Fn() -> Vec<PathBuf>) -> Result<String, String> {
    let mut what = "Stock".to_string();
    if now != Some(Loader::Stock) {
        let (from, backup) = find_stock_backup(d, sticks)?;
        write_at(&d.disk, LOADER_AT as u64, &backup[LOADER_AT..])?;
        if loader_on(&d.disk)? != Some(Loader::Stock) {
            return Err("the stock loader did not take: sector 16 reads back otherwise".into());
        }
        // one from a stick stays in the meter, so the next switch needs no stick
        if !from.starts_with(&d.keep) && stock_backup(&d.keep.join(STOCK_LOADER)).is_err() {
            let _ = keep_file(&d.keep.join(STOCK_LOADER), &backup);
        }
        what = format!("Stock (loader from {})", from.display());
    }
    set_flags(d, false)?;
    Ok(what)
}

/// The loader of an update, before its image: kept in the meter, where the boot choice takes it from when it switches
/// to OpenDM858, and put at sector 16 when ours is there and differs, so the meter boots with the loader of the system
/// it runs. A stock loader at sector 16 stays: that was the owner's choice; one the boot ROM would refuse is replaced.
/// Says whether sector 16 was written.
///
/// What sector 16 held is kept first (`LOADER_BEFORE_UPDATE`, read back before anything is written) and deleted once
/// the new loader reads back right. A write that fails puts it back at once; a meter that stops half way keeps the
/// file, for `emmc-install.sh loader install FILE` over FEL.
pub(super) fn take_update_loader(d: &BootDisk, loader: &[u8]) -> Result<bool, String> {
    if loader_in(loader) != Some(Loader::Ours) {
        return Err(format!("the {OUR_LOADER} of the update is not the OpenDM858 loader"));
    }
    keep_file(&d.keep.join(OUR_LOADER), loader).map_err(|e| format!("cannot keep the update's loader: {e}"))?;
    let at = LOADER_AT as u64;
    if loader_on(&d.disk)? == Some(Loader::Stock) {
        return Ok(false);
    }
    let before = read_at(&d.disk, at, loader.len()).map_err(|e| format!("{}: {e}", d.disk.display()))?;
    if before == loader {
        return Ok(false);
    }
    let bak = d.keep.join(LOADER_BEFORE_UPDATE);
    keep_file(&bak, &before)
        .and_then(|_| if std::fs::read(&bak).ok().as_deref() == Some(&before[..]) { Ok(()) } else { Err("reads back wrong".into()) })
        .map_err(|e| format!("cannot keep the loader it replaces ({}: {e}); nothing written", bak.display()))?;
    let reads_back = |data: &[u8]| read_fresh(&d.disk, at, data.len()).ok().as_deref() == Some(data);
    match write_at(&d.disk, at, loader).and_then(|_| if reads_back(loader) { Ok(()) } else { Err("it reads back wrong".into()) }) {
        Ok(()) => {
            let _ = std::fs::remove_file(&bak);
            Ok(true)
        }
        Err(e) if write_at(&d.disk, at, &before).is_ok() && reads_back(&before) => {
            let _ = std::fs::remove_file(&bak);
            Err(format!("the update's loader did not take ({e}); the previous one is back, the system is not updated"))
        }
        Err(e) => Err(format!(
            "the update's loader did not take ({e}), and the previous one could not be put back: it is in {} - put it back with emmc-install.sh loader install before switching off",
            bak.display()
        )),
    }
}

/// The first good stock loader backup: the ones in the meter, then the ones on the USB sticks; with where it came from.
fn find_stock_backup(d: &BootDisk, sticks: &dyn Fn() -> Vec<PathBuf>) -> Result<(PathBuf, Vec<u8>), String> {
    let in_meter = [
        d.keep.join(STOCK_LOADER),
        d.keep.join(STOCK_LOADER_LATEST),
        d.udisk.join(STOCK_LOADER_LATEST),
        d.udisk.join(STOCK_LOADER),
    ];
    let mut refused = Vec::new();
    let mut look = |path: PathBuf| -> Option<(PathBuf, Vec<u8>)> {
        if !path.exists() {
            return None;
        }
        match stock_backup(&path) {
            Ok(b) => Some((path, b)),
            Err(e) => {
                refused.push(e);
                None
            }
        }
    };
    for path in in_meter {
        if let Some(found) = look(path) {
            return Ok(found);
        }
    }
    for root in sticks() {
        for name in [STOCK_LOADER, STOCK_LOADER_LATEST] {
            if let Some(found) = look(root.join(name)) {
                return Ok(found);
            }
        }
    }
    if refused.is_empty() {
        Err(format!("no stock loader backup: plug in the install stick ({STOCK_LOADER})"))
    } else {
        Err(format!("no usable stock loader backup: {}", refused.join("; ")))
    }
}

/// The first 4 MiB of `path`, if it is a stock loader backup: at least that long (a whole eMMC dump will do), with a
/// stock loader at sector 16. A backup taken after our loader went in holds ours, and would bring nothing back.
fn stock_backup(path: &Path) -> Result<Vec<u8>, String> {
    let name = path.display();
    let file = std::fs::File::open(path).map_err(|e| format!("{name}: {e}"))?;
    let mut head = Vec::with_capacity(BACKUP_LEN);
    file.take(BACKUP_LEN as u64).read_to_end(&mut head).map_err(|e| format!("{name}: {e}"))?;
    if head.len() < BACKUP_LEN {
        return Err(format!("{name}: {} bytes, a backup has {BACKUP_LEN}", head.len()));
    }
    match loader_in(&head[LOADER_AT..]) {
        Some(Loader::Stock) => Ok(head),
        Some(Loader::Ours) => Err(format!("{name} holds the OpenDM858 loader")),
        Some(Loader::Broken) => Err(format!("{name}: its loader is damaged (the boot ROM's checksum fails)")),
        None => Err(format!("{name} holds no loader at sector 16")),
    }
}

/// This meter's stock loader (the first 4 MiB of the user area) kept in the meter: refreshed, since a stock update may
/// have changed it, and read back before our loader may replace it.
fn keep_stock_loader(d: &BootDisk) -> Result<(), String> {
    let head = read_at(&d.disk, 0, BACKUP_LEN).map_err(|e| format!("{}: {e}", d.disk.display()))?;
    let kept = d.keep.join(STOCK_LOADER);
    keep_file(&kept, &head).map_err(|e| format!("cannot keep a copy of the stock loader: {e}"))?;
    stock_backup(&kept).map(|_| ()).map_err(|e| format!("the kept stock loader reads back wrong: {e}"))
}

/// Writes `data` to `path` whole: to a new file first, which then takes the name, so a good copy is never half
/// overwritten.
pub(super) fn keep_file(path: &Path, data: &[u8]) -> Result<(), String> {
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let tmp = path.with_extension("new");
    let mut f = std::fs::File::create(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    f.write_all(data).and_then(|_| f.sync_all()).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The flags the stock loader reads: OpenDM858 (`on`: the boot-recovery command in misc at both offsets, the broken
/// p6 magic) or the stock (misc cleared, "ANDROID!" back).
fn set_flags(d: &BootDisk, on: bool) -> Result<(), String> {
    if on {
        write_at(&d.misc, 0, b"boot-recovery")?;
        write_at(&d.misc, 16 * 1024, b"boot-recovery")?;
        write_at(&d.boot, 0, b"OPEN858!")
    } else {
        write_at(&d.boot, 0, b"ANDROID!")?;
        write_at(&d.misc, 0, &[0u8; 512])?;
        write_at(&d.misc, 16 * 1024, &[0u8; 512])
    }
}

/// Whether the flags send the stock loader to the recovery slot: either misc copy, or the broken p6 magic.
fn flags_on(d: &BootDisk) -> Result<bool, String> {
    let misc = |off| read_at(&d.misc, off, 13).map_err(|e| format!("{}: {e}", d.misc.display()));
    let boot = read_at(&d.boot, 0, 8).map_err(|e| format!("{}: {e}", d.boot.display()))?;
    Ok(misc(0)? == b"boot-recovery" || misc(16 * 1024)? == b"boot-recovery" || boot == b"OPEN858!")
}

/// The image into the recovery slot so that no power cut leaves a half-written image that boots: the flags to the
/// stock first (back as they were at the end), then the header sector blanked, the rest written and read back, and
/// the header sector last. Stopped anywhere, the meter boots the image before, the new one, or the stock - with the
/// slot empty and the flags clear, both loaders boot p6 (our U-Boot's bootcmd and the stock loader's normal path). A
/// write that fails while the system runs puts `old` (the slot as it was) back the same way.
pub(super) fn write_recovery(d: &BootDisk, img: &[u8], old: &[u8]) -> Result<(), String> {
    if img.len() <= 512 || !img.starts_with(b"ANDROID!") {
        return Err("not a boot image".into());
    }
    let flags = flags_on(d)?;
    if flags {
        let magic = read_at(&d.boot, 0, 8).map_err(|e| format!("{}: {e}", d.boot.display()))?;
        if magic != b"ANDROID!" && magic != b"OPEN858!" {
            return Err(format!("{} holds no stock boot image: nothing written", d.boot.display()));
        }
        set_flags(d, false)?;
    }
    let put = |data: &[u8]| -> Result<(), String> {
        let slot = &d.recovery;
        write_at(slot, 0, &[0u8; 512])?;
        write_at(slot, 512, &data[512..])?;
        if read_fresh(slot, 512, data.len() - 512).map_err(|e| e.to_string())? != data[512..] {
            return Err("it reads back wrong".into());
        }
        write_at(slot, 0, &data[..512])?;
        if read_fresh(slot, 0, 512).map_err(|e| e.to_string())? != data[..512] {
            return Err("its header reads back wrong".into());
        }
        Ok(())
    };
    let result = match put(img) {
        Ok(()) => Ok(()),
        Err(e) if read_fresh(&d.recovery, 0, old.len()).ok().as_deref() == Some(old) => {
            Err(format!("the image did not take ({e}); nothing was written"))
        }
        Err(e) => match put(old) {
            Ok(()) => Err(format!("the image did not take ({e}); the previous system is back in the slot")),
            Err(e2) => {
                return Err(format!(
                    "the image did not take ({e}), nor the previous one ({e2}): the meter starts the stock until an update is installed"
                ))
            }
        },
    };
    if flags {
        set_flags(d, true)?;
    }
    result
}

/// The loader at sector 16 of `disk`, if any, checked as the boot ROM checks it.
fn loader_on(disk: &Path) -> Result<Option<Loader>, String> {
    let head = read_fresh(disk, LOADER_AT as u64, LOADER_MAX).map_err(|e| format!("{}: {e}", disk.display()))?;
    Ok(loader_in(&head))
}

/// Reads like `read_at`, but from the eMMC itself: the page cache's copy of the range is dropped first, so a read-back
/// sees what was written, not what was meant to be.
fn read_fresh(path: &Path, off: u64, len: usize) -> std::io::Result<Vec<u8>> {
    let mut f = std::fs::File::open(path)?;
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        // SAFETY: a plain advice call on a descriptor we own; its result does not matter
        unsafe { libc::posix_fadvise(f.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED) };
    }
    f.seek(SeekFrom::Start(off))?;
    let mut buf = vec![0u8; len];
    f.read_exact(&mut buf)?;
    Ok(buf)
}

fn read_at(path: &Path, off: u64, len: usize) -> std::io::Result<Vec<u8>> {
    let mut f = std::fs::File::open(path)?;
    f.seek(SeekFrom::Start(off))?;
    let mut buf = vec![0u8; len];
    f.read_exact(&mut buf)?;
    Ok(buf)
}

/// Writes `data` at `off` of a partition or the whole device (never truncating it), and waits until it is there.
fn write_at(path: &Path, off: u64, data: &[u8]) -> Result<(), String> {
    let name = path.display();
    let mut f = std::fs::OpenOptions::new().write(true).open(path).map_err(|e| format!("{name}: {e}"))?;
    f.seek(SeekFrom::Start(off)).map_err(|e| format!("{name}: {e}"))?;
    f.write_all(data).map_err(|e| format!("{name}: {e}"))?;
    f.sync_all().map_err(|e| format!("{name}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A meter made of files in a fresh folder: a 6 MiB "eMMC" with a partition table in sectors 0 and 1, the stock
    /// loader at sector 16 and data after it, p6 with the stock boot image's magic, a cleared misc, and our loader
    /// kept in the meter, as the install leaves it.
    struct Meter {
        d: BootDisk,
        root: PathBuf,
    }

    impl Meter {
        fn new(test: &str) -> Self {
            let root = std::env::temp_dir().join(format!("opendm858-boot-{test}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("keep")).unwrap();
            let d = BootDisk {
                disk: root.join("mmcblk0"),
                boot: root.join("mmcblk0p6"),
                misc: root.join("mmcblk0p9"),
                recovery: root.join("mmcblk0p10"),
                keep: root.join("keep"),
                udisk: root.join("udisk"),
            };
            let mut disk = pattern(6 * 1024 * 1024, 1);
            disk[0..512].copy_from_slice(&table(0x11));
            disk[512..1024].copy_from_slice(&table(0x22));
            disk[LOADER_AT..LOADER_AT + 32 * 1024].copy_from_slice(&stock());
            std::fs::write(&d.disk, &disk).unwrap();
            let mut boot = pattern(8 * 1024, 2);
            boot[0..8].copy_from_slice(b"ANDROID!");
            std::fs::write(&d.boot, &boot).unwrap();
            std::fs::write(&d.misc, vec![0u8; 32 * 1024]).unwrap();
            std::fs::write(&d.recovery, vec![0u8; 1024 * 1024]).unwrap();
            std::fs::write(d.keep.join(OUR_LOADER), ours()).unwrap();
            Self { d, root }
        }

        /// The three places a switch writes, to compare.
        fn state(&self) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
            (std::fs::read(&self.d.disk).unwrap(), std::fs::read(&self.d.boot).unwrap(), std::fs::read(&self.d.misc).unwrap())
        }

        /// Our loader at sector 16 and the flags set, with no copy of the stock loader in the meter; returns the stock
        /// loader's backup.
        fn installed_by_the_gel(&self) -> Vec<u8> {
            let backup = std::fs::read(&self.d.disk).unwrap()[..BACKUP_LEN].to_vec();
            write_at(&self.d.disk, LOADER_AT as u64, &ours()).unwrap();
            set_flags(&self.d, true).unwrap();
            backup
        }

        fn stick(&self, files: &[(&str, &[u8])]) -> PathBuf {
            let stick = self.root.join("stick");
            std::fs::create_dir_all(&stick).unwrap();
            for (name, data) in files {
                std::fs::write(stick.join(name), data).unwrap();
            }
            stick
        }
    }

    impl Drop for Meter {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn pattern(len: usize, seed: u8) -> Vec<u8> {
        (0..len).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect()
    }

    fn table(seed: u8) -> Vec<u8> {
        let mut s = vec![seed; 512];
        s[510] = 0x55;
        s[511] = 0xaa;
        s
    }

    /// The stock boot0's header, as the unit's sector 16 holds it, and the rest of its 32 KiB.
    fn stock() -> Vec<u8> {
        let mut b = pattern(32 * 1024, 3);
        b[0..0x30].fill(0);
        b[0..4].copy_from_slice(&[0xcc, 0x00, 0x00, 0xea]);
        b[4..12].copy_from_slice(b"eGON.BT0");
        b[0x10..0x14].copy_from_slice(&[0x00, 0x80, 0x00, 0x00]);
        b[0x14..0x18].copy_from_slice(&[0x30, 0x00, 0x00, 0x00]);
        b[0x2c..0x2f].copy_from_slice(b"4.0");
        seal(b)
    }

    /// The checksum the boot ROM checks (egon_ok), over the length the header gives.
    fn seal(mut b: Vec<u8>) -> Vec<u8> {
        let len = u32::from_le_bytes(b[0x10..0x14].try_into().unwrap()) as usize;
        b[0xc..0x10].copy_from_slice(&0x5F0A_6C39u32.to_le_bytes());
        let sum = (0..len).step_by(4).fold(0u32, |t, i| t.wrapping_add(u32::from_le_bytes(b[i..i + 4].try_into().unwrap())));
        b[0xc..0x10].copy_from_slice(&sum.to_le_bytes());
        b
    }

    /// Our falcon loader of another release: the same header, another body.
    fn ours_next() -> Vec<u8> {
        let mut b = ours();
        b[20000..20005].copy_from_slice(b"next!");
        seal(b)
    }

    /// A loader whose write stopped half way: our header, the rest of another.
    fn torn() -> Vec<u8> {
        let mut b = ours_next();
        let rest: Vec<u8> = stock()[4096..].iter().cycle().take(b.len() - 4096).copied().collect();
        b[4096..].copy_from_slice(&rest);
        b
    }

    /// A boot image with our layout: zImage at 0x42000000, DTB at 0x43000000, initramfs at 0x43400000.
    fn image() -> Vec<u8> {
        image_at(0x4340_0000)
    }

    /// A boot image with its initramfs at `ramdisk`.
    fn image_at(ramdisk: u32) -> Vec<u8> {
        let mut b = pattern(64 * 1024, 5);
        b[0..64].fill(0);
        b[0..8].copy_from_slice(b"ANDROID!");
        for (at, v) in [(8, 0x8000u32), (12, 0x4200_0000), (16, 0x6000), (20, ramdisk), (24, 0x800), (28, 0x4300_0000), (36, 2048)] {
            b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
        b
    }

    /// Our falcon loader's header (a mainline U-Boot SPL), and a body.
    fn ours() -> Vec<u8> {
        let mut b = pattern(100 * 1024, 4);
        b[0..0x30].fill(0);
        b[0..4].copy_from_slice(&[0x16, 0x00, 0x00, 0xea]);
        b[4..12].copy_from_slice(b"eGON.BT0");
        b[0x10..0x14].copy_from_slice(&[0x00, 0x60, 0x00, 0x00]);
        b[0x14..0x18].copy_from_slice(b"SPL\x02");
        b[0x2c..0x30].copy_from_slice(b"sun8");
        seal(b)
    }

    fn no_sticks() -> Vec<PathBuf> {
        Vec::new()
    }

    #[test]
    fn a_round_trip_brings_the_stock_back_byte_for_byte() {
        let m = Meter::new("round-trip");
        let before = m.state();
        assert!(!boots_opendm858(&m.d));
        assert_eq!(switch(&m.d, true, &no_sticks).unwrap(), "OpenDM858");
        // the stock loader was kept before ours went in
        assert_eq!(std::fs::read(m.d.keep.join(STOCK_LOADER)).unwrap(), before.0[..BACKUP_LEN]);
        let (disk, boot, misc) = m.state();
        assert_eq!(disk[LOADER_AT..LOADER_AT + ours().len()], ours()[..]);
        assert_eq!(&boot[..8], b"OPEN858!");
        assert_eq!(&misc[..13], b"boot-recovery");
        assert_eq!(&misc[16 * 1024..16 * 1024 + 13], b"boot-recovery");
        assert!(boots_opendm858(&m.d));
        // and back: every byte as it was
        let what = switch(&m.d, false, &no_sticks).unwrap();
        assert!(what.starts_with("Stock (loader from"), "{what}");
        assert_eq!(m.state(), before);
        assert!(!boots_opendm858(&m.d));
    }

    #[test]
    fn a_meter_the_gel_installed_comes_back_with_the_backup_from_its_stick() {
        let m = Meter::new("gel");
        let before = m.state();
        let backup = m.installed_by_the_gel();
        // the old toggle's half switch: our loader, the flags cleared - it boots OpenDM858, and says so now
        set_flags(&m.d, false).unwrap();
        assert!(boots_opendm858(&m.d));
        set_flags(&m.d, true).unwrap();
        let installed = m.state();
        // no stick: refused, and nothing written
        let e = switch(&m.d, false, &no_sticks).unwrap_err();
        assert!(e.starts_with("no stock loader backup"), "{e}");
        assert_eq!(m.state(), installed);
        // the stick with its backup: the stock back, and the backup kept in the meter for the next time
        let stick = m.stick(&[(STOCK_LOADER, &backup)]);
        let what = switch(&m.d, false, &|| vec![stick.clone()]).unwrap();
        assert!(what.contains("stick"), "{what}");
        assert_eq!(m.state(), before);
        assert_eq!(std::fs::read(m.d.keep.join(STOCK_LOADER)).unwrap(), backup);
    }

    #[test]
    fn a_backup_holding_our_loader_or_too_short_is_refused() {
        let m = Meter::new("refused");
        let mut wrong = m.installed_by_the_gel();
        wrong[LOADER_AT..LOADER_AT + ours().len()].copy_from_slice(&ours());
        let short = vec![0u8; 1024 * 1024];
        let stick = m.stick(&[(STOCK_LOADER, &wrong), (STOCK_LOADER_LATEST, &short)]);
        let installed = m.state();
        let e = switch(&m.d, false, &|| vec![stick.clone()]).unwrap_err();
        assert!(e.contains("holds the OpenDM858 loader") && e.contains("1048576 bytes"), "{e}");
        assert_eq!(m.state(), installed);
    }

    #[test]
    fn the_partition_table_stays_whatever_the_backup_holds() {
        let m = Meter::new("table");
        let before = m.state();
        let mut backup = m.installed_by_the_gel();
        // a backup with another table in sectors 0 and 1, and a whole eMMC dump's worth after its 4 MiB
        backup[0..512].copy_from_slice(&table(0x77));
        backup[512..1024].copy_from_slice(&table(0x88));
        backup.extend(pattern(2 * 1024 * 1024, 9));
        let stick = m.stick(&[(STOCK_LOADER, &backup)]);
        switch(&m.d, false, &|| vec![stick.clone()]).unwrap();
        let (disk, ..) = m.state();
        assert_eq!(disk[..LOADER_AT], before.0[..LOADER_AT], "sectors 0-15 untouched");
        assert_eq!(disk[LOADER_AT..BACKUP_LEN], backup[LOADER_AT..BACKUP_LEN]);
        assert_eq!(disk[BACKUP_LEN..], before.0[BACKUP_LEN..], "nothing past the first 4 MiB");
    }

    #[test]
    fn the_flags_alone_bring_the_stock_back_when_its_loader_is_still_there() {
        // installed without our loader (opendm858-no-loader.txt, or emmc-install.sh install): no backup is needed
        let m = Meter::new("flags");
        set_flags(&m.d, true).unwrap();
        assert!(boots_opendm858(&m.d));
        let (disk_before, ..) = m.state();
        assert_eq!(switch(&m.d, false, &no_sticks).unwrap(), "Stock");
        let (disk, boot, misc) = m.state();
        assert_eq!(disk, disk_before);
        assert_eq!(&boot[..8], b"ANDROID!");
        assert!(misc.iter().all(|&b| b == 0));
        assert!(!boots_opendm858(&m.d));
    }

    #[test]
    fn without_a_loader_of_ours_the_stock_loader_boots_opendm858_by_the_misc_command() {
        let m = Meter::new("misc-only");
        let _ = std::fs::remove_file(m.d.keep.join(OUR_LOADER));
        let disk = std::fs::read(&m.d.disk).unwrap();
        let boot = std::fs::read(&m.d.boot).unwrap();
        assert!(!boots_opendm858(&m.d));
        assert_eq!(switch(&m.d, true, &no_sticks).unwrap(), "OpenDM858 (by the stock loader)");
        assert!(boots_opendm858(&m.d));
        // only misc changed: the stock loader and the stock boot image are as they were
        assert_eq!(std::fs::read(&m.d.disk).unwrap(), disk);
        assert_eq!(std::fs::read(&m.d.boot).unwrap(), boot);
        let misc = std::fs::read(&m.d.misc).unwrap();
        assert_eq!(&misc[..13], b"boot-recovery");
        assert_eq!(&misc[16384..16384 + 13], b"boot-recovery");
        // and back
        switch(&m.d, false, &no_sticks).unwrap();
        assert!(!boots_opendm858(&m.d));
        assert_eq!(std::fs::read(&m.d.disk).unwrap(), disk);
    }

    #[test]
    fn switching_to_opendm858_needs_our_loader_and_a_copy_of_the_stock_one() {
        let m = Meter::new("needs");
        let before = m.state();
        // our loader kept wrong, or not at all
        std::fs::write(m.d.keep.join(OUR_LOADER), stock()).unwrap();
        let e = switch(&m.d, true, &no_sticks).unwrap_err();
        assert!(e.ends_with("not the OpenDM858 loader"), "{e}");
        // the stock loader cannot be kept (something in the way of its copy): ours does not go in
        std::fs::write(m.d.keep.join(OUR_LOADER), ours()).unwrap();
        std::fs::create_dir_all(m.d.keep.join(STOCK_LOADER).with_extension("new")).unwrap();
        let e = switch(&m.d, true, &no_sticks).unwrap_err();
        assert!(e.starts_with("cannot keep a copy of the stock loader"), "{e}");
        assert_eq!(m.state(), before);
    }

    #[test]
    fn a_p6_without_the_stock_boot_image_is_not_written() {
        let m = Meter::new("p6");
        write_at(&m.d.boot, 0, b"SOMETHNG").unwrap();
        let before = m.state();
        for on in [true, false] {
            let e = switch(&m.d, on, &no_sticks).unwrap_err();
            assert!(e.ends_with("holds no stock boot image"), "{e}");
            assert_eq!(m.state(), before);
        }
    }

    use super::super::update::install_package_on;

    /// A GEL as build-gel.py packs it: tools/opendm858-boot.img, and the loader.
    fn gel(m: &Meter, image: &[u8], loader: Option<&[u8]>) -> PathBuf {
        let dir = m.root.join("gel");
        std::fs::create_dir_all(dir.join("tools")).unwrap();
        std::fs::write(dir.join("tools/opendm858-boot.img"), image).unwrap();
        if let Some(l) = loader {
            std::fs::write(dir.join("tools").join(OUR_LOADER), l).unwrap();
        }
        let pkg = m.root.join("OpenDM858Update.GEL");
        let packed = std::process::Command::new("tar").arg("-czf").arg(&pkg).arg("-C").arg(&dir).arg("tools").status().unwrap();
        assert!(packed.success());
        pkg
    }

    fn slot(m: &Meter) -> Vec<u8> {
        std::fs::read(&m.d.recovery).unwrap()[..64 * 1024].to_vec()
    }

    #[test]
    fn an_update_puts_its_loader_in_first_when_ours_is_at_sector_16() {
        let m = Meter::new("update-ours");
        m.installed_by_the_gel();
        let pkg = gel(&m, &image(), Some(&ours_next()));
        let msg = install_package_on(&m.d, &pkg, &m.root.join("tmp")).unwrap();
        assert!(msg.ends_with("new loader"), "{msg}");
        let (disk, ..) = m.state();
        assert_eq!(disk[LOADER_AT..LOADER_AT + ours_next().len()], ours_next()[..]);
        assert_eq!(slot(&m), image());
        assert_eq!(std::fs::read(m.d.keep.join(OUR_LOADER)).unwrap(), ours_next());
        assert!(!m.d.keep.join(LOADER_BEFORE_UPDATE).exists(), "the copy of the replaced loader goes once the new one is in");
        // the same loader again: sector 16 is not written
        let (disk_before, ..) = m.state();
        let msg = install_package_on(&m.d, &pkg, &m.root.join("tmp")).unwrap();
        assert!(!msg.ends_with("new loader"), "{msg}");
        assert_eq!(m.state().0, disk_before);
    }

    #[test]
    fn the_loader_an_update_replaces_is_kept_until_the_new_one_is_in() {
        let m = Meter::new("update-copy");
        m.installed_by_the_gel();
        let before = (m.state(), std::fs::read(&m.d.recovery).unwrap());
        let pkg = gel(&m, &image(), Some(&ours_next()));
        // no room for the copy (something in the way of it): nothing is written
        std::fs::create_dir_all(m.d.keep.join(LOADER_BEFORE_UPDATE).with_extension("new")).unwrap();
        let e = install_package_on(&m.d, &pkg, &m.root.join("tmp")).unwrap_err();
        assert!(e.starts_with("cannot keep the loader it replaces"), "{e}");
        assert!((m.state(), std::fs::read(&m.d.recovery).unwrap()) == before);
        std::fs::remove_dir_all(m.d.keep.join(LOADER_BEFORE_UPDATE).with_extension("new")).unwrap();
        // sector 16 cannot be written (a read-only "eMMC"; root writes it anyway): the copy stays, named in the error
        if !is_root() {
            let mut ro = std::fs::metadata(&m.d.disk).unwrap().permissions();
            ro.set_readonly(true);
            std::fs::set_permissions(&m.d.disk, ro).unwrap();
            let e = install_package_on(&m.d, &pkg, &m.root.join("tmp")).unwrap_err();
            assert!(e.contains(LOADER_BEFORE_UPDATE), "{e}");
            assert_eq!(std::fs::read(m.d.keep.join(LOADER_BEFORE_UPDATE)).unwrap(), ours());
            assert!((m.state(), std::fs::read(&m.d.recovery).unwrap()) == before, "the image waits for the loader");
            let mut rw = std::fs::metadata(&m.d.disk).unwrap().permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            rw.set_readonly(false);
            std::fs::set_permissions(&m.d.disk, rw).unwrap();
        }
    }

    #[test]
    fn an_update_leaves_the_stock_loader_and_keeps_its_own() {
        let m = Meter::new("update-stock");
        let (disk_before, ..) = m.state();
        let pkg = gel(&m, &image(), Some(&ours_next()));
        install_package_on(&m.d, &pkg, &m.root.join("tmp")).unwrap();
        assert_eq!(m.state().0, disk_before);
        assert_eq!(slot(&m), image());
        assert_eq!(std::fs::read(m.d.keep.join(OUR_LOADER)).unwrap(), ours_next());
    }

    #[test]
    fn an_update_whose_loader_is_not_ours_writes_nothing() {
        let m = Meter::new("update-wrong-loader");
        let before = (m.state(), std::fs::read(&m.d.recovery).unwrap(), std::fs::read(m.d.keep.join(OUR_LOADER)).unwrap());
        let pkg = gel(&m, &image(), Some(&stock()));
        let e = install_package_on(&m.d, &pkg, &m.root.join("tmp")).unwrap_err();
        assert!(e.ends_with("is not the OpenDM858 loader"), "{e}");
        assert!((m.state(), std::fs::read(&m.d.recovery).unwrap(), std::fs::read(m.d.keep.join(OUR_LOADER)).unwrap()) == before);
    }

    #[test]
    fn a_bare_image_takes_the_loader_next_to_it() {
        let m = Meter::new("update-bare");
        let (disk_before, ..) = m.state();
        let dir = m.root.join("release");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("opendm858-boot.img"), image()).unwrap();
        std::fs::write(dir.join(OUR_LOADER), ours_next()).unwrap();
        install_package_on(&m.d, &dir.join("opendm858-boot.img"), &m.root.join("tmp")).unwrap();
        assert_eq!(m.state().0, disk_before);
        assert_eq!(slot(&m), image());
        assert_eq!(std::fs::read(m.d.keep.join(OUR_LOADER)).unwrap(), ours_next());
    }

    #[test]
    fn the_boot_roms_checksum_tells_a_whole_loader_from_a_torn_one() {
        assert_eq!(loader_in(&ours()), Some(Loader::Ours));
        assert_eq!(loader_in(&stock()), Some(Loader::Stock));
        assert_eq!(loader_in(&torn()), Some(Loader::Broken));
        let mut flipped = ours();
        flipped[10000] ^= 1;
        assert_eq!(loader_in(&flipped), Some(Loader::Broken));
        // a flipped bit after the SPL is not the boot ROM's business
        let mut after = ours();
        after[90000] ^= 1;
        assert_eq!(loader_in(&after), Some(Loader::Ours));
    }

    #[test]
    fn a_damaged_loader_in_an_update_writes_nothing() {
        let m = Meter::new("update-damaged-loader");
        m.installed_by_the_gel();
        let before = (m.state(), std::fs::read(&m.d.recovery).unwrap());
        let mut damaged = ours_next();
        damaged[10000] ^= 1;
        let pkg = gel(&m, &image(), Some(&damaged));
        let e = install_package_on(&m.d, &pkg, &m.root.join("tmp")).unwrap_err();
        assert!(e.ends_with("is not the OpenDM858 loader"), "{e}");
        assert!((m.state(), std::fs::read(&m.d.recovery).unwrap()) == before);
    }

    #[test]
    fn an_update_mends_a_torn_loader_at_sector_16() {
        let m = Meter::new("update-torn");
        m.installed_by_the_gel();
        write_at(&m.d.disk, LOADER_AT as u64, &torn()).unwrap();
        let pkg = gel(&m, &image(), Some(&ours_next()));
        install_package_on(&m.d, &pkg, &m.root.join("tmp")).unwrap();
        assert_eq!(loader_on(&m.d.disk).unwrap(), Some(Loader::Ours));
        assert_eq!(m.state().0[LOADER_AT..LOADER_AT + ours_next().len()], ours_next()[..]);
    }

    #[test]
    fn boot_default_off_mends_a_torn_loader_too() {
        let m = Meter::new("off-torn");
        let backup = m.installed_by_the_gel();
        write_at(&m.d.disk, LOADER_AT as u64, &torn()).unwrap();
        let stick = m.stick(&[(STOCK_LOADER, &backup)]);
        switch(&m.d, false, &|| vec![stick.clone()]).unwrap();
        assert_eq!(loader_on(&m.d.disk).unwrap(), Some(Loader::Stock));
    }

    #[test]
    fn an_image_the_loader_would_not_boot_needs_its_own() {
        let m = Meter::new("update-bounds");
        m.installed_by_the_gel();
        let before = (m.state(), std::fs::read(&m.d.recovery).unwrap());
        let dir = m.root.join("release");
        std::fs::create_dir_all(&dir).unwrap();
        // the initramfs above what our loader takes: refused without its loader
        std::fs::write(dir.join("opendm858-boot.img"), image_at(0x4A40_0000)).unwrap();
        let e = install_package_on(&m.d, &dir.join("opendm858-boot.img"), &m.root.join("tmp")).unwrap_err();
        assert!(e.contains("does not boot this image"), "{e}");
        assert!((m.state(), std::fs::read(&m.d.recovery).unwrap()) == before);
        // inside them it goes in
        std::fs::write(dir.join("opendm858-boot.img"), image()).unwrap();
        install_package_on(&m.d, &dir.join("opendm858-boot.img"), &m.root.join("tmp")).unwrap();
        assert_eq!(slot(&m), image());
        assert!(falcon_takes(&image()) && !falcon_takes(&image_at(0x4A40_0000)) && !falcon_takes(&image_at(0x4340_0800)));
    }

    #[test]
    fn the_slot_is_written_with_the_flags_put_back() {
        let m = Meter::new("slot-flags");
        m.installed_by_the_gel();
        let flags_before = (m.state().1, m.state().2);
        let old = std::fs::read(&m.d.recovery).unwrap();
        write_recovery(&m.d, &image(), &old).unwrap();
        assert_eq!(slot(&m), image());
        assert_eq!((m.state().1, m.state().2), flags_before, "the flags are back as they were");
        // a slot that refuses writes (root writes anyway): nothing written, the flags back too
        if !is_root() {
            let mut ro = std::fs::metadata(&m.d.recovery).unwrap().permissions();
            ro.set_readonly(true);
            std::fs::set_permissions(&m.d.recovery, ro).unwrap();
            let held = std::fs::read(&m.d.recovery).unwrap();
            let e = write_recovery(&m.d, &image_at(0x4350_0000), &held).unwrap_err();
            assert!(e.contains("nothing was written"), "{e}");
            assert_eq!(std::fs::read(&m.d.recovery).unwrap(), held);
            assert_eq!((m.state().1, m.state().2), flags_before);
        }
    }

    /// Root may write a loop device; elsewhere (a PC, Windows) the tests that need it are skipped.
    fn is_root() -> bool {
        #[cfg(unix)]
        return unsafe { libc::geteuid() } == 0;
        #[cfg(not(unix))]
        return false;
    }
}
