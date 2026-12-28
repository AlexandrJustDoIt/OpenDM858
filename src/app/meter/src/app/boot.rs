// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! What the meter starts at power-on: the choice between the two systems (System > Starts with), and the update that
//! replaces ours, written so that the meter starts one system or the other wherever the power goes.
//!
//! Two things decide it (docs/dm858-boot.md):
//! - the loader the R40's boot ROM starts: the one at user-area sector 16, or the spare copy at sector 256 when that
//!   one fails its check. The stock loader (Allwinner's boot0) reads the flags below and boots the stock system (p6) or
//!   the recovery slot (p10, OpenDM858); our falcon loader (a mainline U-Boot SPL) boots the recovery slot whatever the
//!   flags say, and can start nothing else;
//! - the flags the stock loader goes by: the boot-recovery command at the start of misc (p9) sends it to the recovery
//!   slot, and the magic of the stock boot image in p6 ("ANDROID!", or "OPEN858!") keeps it from the stock system.
//!   Without the command and with the magic broken it starts nothing at all ([`set_flags`]).
//!
//! So every write goes in with a whole system to start behind it: a loader to sector 16 only with the stock one whole
//! in the spare place ([`put_loader`]), and an image into the recovery slot only with the stock loader at sector 16 as
//! well and the flags at the stock ([`update`]). Stopped anywhere, the meter starts OpenDM858 by our loader, or the
//! stock by its own; never one system by the other's loader, unless the owner has it so.
//!
//! The stock loader comes from a backup: the first 4 MiB of the user area as they were before. It is written back only
//! from sector 16 on - the partition table (the MBR in sector 0, the 13 extended records in sectors 1-13) stays as it
//! is, whatever the file holds there. Everything a switch or an update needs is checked before anything is written, so
//! a refused one leaves the meter as it was.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use log::warn;

use super::update::blkdev;

/// Where the boot ROM looks for a loader: user-area sector 16, and sector 256 when that one fails its check.
const LOADER_AT: usize = 8 * 1024;
const SPARE_AT: usize = 128 * 1024;
/// What each of the two places holds: the stock boot0, or our loader's SPL with its padding.
const PLACE_LEN: usize = 32 * 1024;
/// A loader backup: the first 4 MiB of the user area, what the installs save.
const BACKUP_LEN: usize = 4 * 1024 * 1024;
/// The copy of the stock loader kept in the meter, and the name the GEL install gives it on the stick.
pub const STOCK_LOADER: &str = "opendm858-stock-loader.img";
/// The name emmc-install.sh gives its stock loader backups.
const STOCK_LOADER_LATEST: &str = "dm858-stock-loader-latest.img";
/// Copies that nothing reads: an update deletes them.
const LEFTOVERS: [&str; 2] = ["opendm858-p10-backup.img", "opendm858-loader-before-update.bin"];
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
    /// boot ROM skips it.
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

/// Our loader out of its `file`, as it goes to sector 16: the SPL and its padding. The U-Boot behind them is for FEL
/// boots.
fn ours_in(file: &[u8]) -> Option<&[u8]> {
    file.get(..PLACE_LEN).filter(|b| loader_in(b) == Some(Loader::Ours))
}

/// The stock loader out of a `backup`, as it goes to sector 16.
fn stock_in(backup: &[u8]) -> &[u8] {
    &backup[LOADER_AT..LOADER_AT + PLACE_LEN]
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

/// What our falcon loader accepts in an image header (src/uboot/dm858-falcon.h, which check-layout.sh
/// holds these to): each part 4 KiB aligned, inside the RAM the boot may use and apart from the others, the zImage
/// below 0x48000000. An image outside them needs the loader of its own release.
const RAM_LO: u32 = 0x4000_0000;
const RAM_HI: u32 = 0x4A00_0000;
const ZIMAGE_HI: u32 = 0x4800_0000;

/// Whether our loader boots the image whose header is `h` (at least 40 bytes).
fn falcon_takes(h: &[u8]) -> bool {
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
    let inside =
        |at: u64, len: u64, hi: u32| len > 0 && at.is_multiple_of(4096) && at >= RAM_LO as u64 && at + len <= hi as u64;
    let apart = |a: u64, an: u64, b: u64, bn: u64| a + an <= b || b + bn <= a;
    inside(kernel, klen, ZIMAGE_HI)
        && inside(ramdisk, rlen, RAM_HI)
        && inside(dtb, dlen, RAM_HI)
        && apart(kernel, klen, ramdisk, rlen)
        && apart(kernel, klen, dtb, dlen)
        && apart(ramdisk, rlen, dtb, dlen)
}

/// Where the boot choice lives: the eMMC's user area (its loader), the stock boot image (p6), misc (p9), the recovery
/// slot (p10) with OpenDM858, the folder in the meter that keeps the two loaders, and the UDISK folder, where
/// emmc-install.sh puts a stock loader backup.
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

/// The USB sticks, mounted and listed: asked only when the stock loader has to come from one.
pub(super) type Sticks<'a> = &'a dyn Fn() -> Vec<PathBuf>;

/// Makes the meter boot OpenDM858 (`on`) or the stock at power-on; says what it did, for the toast.
pub(super) fn switch(d: &BootDisk, on: bool, sticks: Sticks) -> Result<String, String> {
    let now = loader_on(&d.disk)?;
    flags_can_change(d)?;
    if on {
        to_opendm858(d, now, sticks)
    } else {
        to_stock(d, now, sticks)
    }
}

/// Our loader from its kept copy, then the flags; and before it replaces the stock loader, a copy of that in the meter.
/// Stopped before our loader is whole, the stock one starts the stock. A slot without an image our loader boots, as a
/// failed update can leave it, is refused: the screen would stay dark.
fn to_opendm858(d: &BootDisk, now: Option<Loader>, sticks: Sticks) -> Result<String, String> {
    let path = d.keep.join(OUR_LOADER);
    let file = std::fs::read(&path).map_err(|_| format!("no {} (the install keeps one)", path.display()))?;
    let ours = ours_in(&file).ok_or_else(|| format!("{}: not the OpenDM858 loader", path.display()))?;
    if !falcon_takes(&read_at(&d.recovery, 0, 64)?) {
        return Err(format!("{} holds no image to start: install an update first", d.recovery.display()));
    }
    if now == Some(Loader::Stock) {
        keep_stock_loader(d)?;
    }
    if !holds(&d.disk, LOADER_AT, ours) {
        put_loader(d, ours, &find_stock_backup(d, sticks)?.1)?;
    }
    set_flags(d, true)?;
    Ok("OpenDM858".into())
}

/// The flags, and with our loader at sector 16, or one the boot ROM would refuse, the stock loader from a backup.
/// Stopped before that one is in, our loader starts OpenDM858 whatever the flags say.
fn to_stock(d: &BootDisk, now: Option<Loader>, sticks: Sticks) -> Result<String, String> {
    if now == Some(Loader::Stock) {
        set_flags(d, false)?;
        return Ok("Stock".into());
    }
    let (from, backup) = find_stock_backup(d, sticks)?;
    set_flags(d, false)?;
    put_loader(d, stock_in(&backup), &backup)?;
    // one from elsewhere stays in the meter, so the next switch needs no stick
    if !from.starts_with(&d.keep) && stock_backup(&d.keep.join(STOCK_LOADER)).is_err() {
        let _ = keep_file(&d.keep.join(STOCK_LOADER), &backup);
    }
    Ok(format!("Stock (loader from {})", from.display()))
}

/// An update: `img` into the recovery slot, which holds `old`, and the update's `loader` to sector 16 when ours is
/// there, or one the boot ROM would refuse; an image that comes without one keeps ours. A stock loader at sector 16
/// stays: that was the owner's choice. Says whether sector 16 got another loader.
///
/// Our loader has nothing to start while the slot is written, so the stock system stands in. Stopped by a power cut,
/// the meter starts
/// 1. the version before, by our loader, while the flags go to the stock and its loader into the spare place;
/// 2. the stock, while its loader goes to sector 16, the image into the slot and our loader back to sector 16;
/// 3. the new version, once our loader is whole there and while the flags follow.
///
/// A write that fails while the system runs is undone: the image before, our loader and the flags are back. Where that
/// fails too, the meter starts the stock.
pub(super) fn update(
    d: &BootDisk,
    loader: Option<&[u8]>,
    img: &[u8],
    old: &[u8],
    sticks: Sticks,
) -> Result<bool, String> {
    if img.len() <= 512 || !img.starts_with(b"ANDROID!") {
        return Err("not a boot image".into());
    }
    let now = loader_on(&d.disk)?;
    let stays = now == Some(Loader::Stock);
    let flags = !stays || flags_on(d)?;
    if flags {
        flags_can_change(d)?;
    }
    let before = read_fresh(&d.disk, LOADER_AT, PLACE_LEN)?;
    let kept = std::fs::read(d.keep.join(OUR_LOADER)).unwrap_or_default();
    let new = match loader {
        Some(l) => ours_in(l).ok_or(format!("the {OUR_LOADER} of the update is not the OpenDM858 loader"))?,
        None if stays => &[],
        None if !falcon_takes(img) => {
            return Err(format!(
                "OpenDM858's loader does not boot this image - put the {OUR_LOADER} of its release next to it"
            ))
        }
        None => (ours_in(&before).or(ours_in(&kept)))
            .ok_or(format!("no loader for this image - put its {OUR_LOADER} next to it"))?,
    };
    let backup = if stays { Vec::new() } else { find_stock_backup(d, sticks)?.1 };
    if let Some(l) = loader {
        keep_file(&d.keep.join(OUR_LOADER), l).map_err(|e| format!("cannot keep the update's loader: {e}"))?;
    }

    // the stock stands in, then the image
    let mut result = if flags { set_flags(d, false) } else { Ok(()) };
    if !stays {
        result = result.and_then(|()| put_loader(d, stock_in(&backup), &backup));
    }
    let mut whole = old.starts_with(b"ANDROID!");
    if result.is_ok() {
        result = put_whole(&d.recovery, 0, img);
        whole = result.is_ok() || whole && (holds(&d.recovery, 0, old) || put_whole(&d.recovery, 0, old).is_ok());
    }
    // with a whole image in the slot again, the new one or the one before: our loader, then the flags
    let ours = match result {
        Ok(()) => Some(new),
        Err(_) => (now == Some(Loader::Ours)).then_some(&before[..]),
    };
    let back = whole && (stays || ours.is_some_and(|l| put_loader(d, l, &backup).is_ok()));
    if !back {
        if !stays {
            let _ = put_loader(d, stock_in(&backup), &backup);
        }
        let e = result.err().unwrap_or("its loader did not take".into());
        return Err(format!("{e}: the meter starts the stock until an update is installed"));
    }
    let flagged = if flags { set_flags(d, true) } else { Ok(()) };
    result.map_err(|e| format!("nothing installed: {e}"))?;
    if let Err(e) = flagged {
        if stays {
            return Err(format!("installed, but the meter may start the stock: {e}"));
        }
        // (our loader starts the slot whatever they say)
        warn!("update: the start flags did not take: {e}");
    }
    for name in LEFTOVERS {
        let _ = std::fs::remove_file(d.keep.join(name));
    }
    Ok(!stays && before != new)
}

/// `loader` to sector 16, unless it is there; before that everything behind its place as `backup`, the stock's, has it:
/// with the stock loader whole in the spare place the boot ROM finds one whole loader at every moment.
fn put_loader(d: &BootDisk, loader: &[u8], backup: &[u8]) -> Result<(), String> {
    if holds(&d.disk, LOADER_AT, loader) {
        return Ok(());
    }
    let behind = LOADER_AT + PLACE_LEN;
    put(&d.disk, behind, &backup[behind..])?;
    put_whole(&d.disk, LOADER_AT, loader)
}

/// `data` at `off` of a partition or of the user area so that a power cut leaves nothing half written that looks whole:
/// its first sector blanked, then the rest, the first sector last.
fn put_whole(path: &Path, off: usize, data: &[u8]) -> Result<(), String> {
    put(path, off, &[0; 512])?;
    put(path, off + 512, &data[512..])?;
    put(path, off, &data[..512])
}

/// `data` at `off` of a partition or of the user area, unless it is there; read back before anything else is written.
fn put(path: &Path, off: usize, data: &[u8]) -> Result<(), String> {
    if holds(path, off, data) {
        return Ok(());
    }
    write_at(path, off, data)?;
    read_back(path, off, data)
}

/// The first good stock loader backup: the ones in the meter, then the user area itself while the spare copy is there,
/// then the ones on the USB sticks; with where it came from.
fn find_stock_backup(d: &BootDisk, sticks: Sticks) -> Result<(PathBuf, Vec<u8>), String> {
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
    let mut head = read_at(&d.disk, 0, BACKUP_LEN)?;
    head.copy_within(SPARE_AT..SPARE_AT + PLACE_LEN, LOADER_AT);
    if loader_in(stock_in(&head)) == Some(Loader::Stock) {
        return Ok((d.disk.clone(), head));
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
        Some(Loader::Stock) => {
            // (one taken while something covered the spare copy gets it back)
            if loader_in(&head[SPARE_AT..]) != Some(Loader::Stock) {
                head.copy_within(LOADER_AT..LOADER_AT + PLACE_LEN, SPARE_AT);
            }
            Ok(head)
        }
        Some(Loader::Ours) => Err(format!("{name} holds the OpenDM858 loader")),
        Some(Loader::Broken) => Err(format!("{name}: its loader is damaged (the boot ROM's checksum fails)")),
        None => Err(format!("{name} holds no loader at sector 16")),
    }
}

/// This meter's stock loader (the first 4 MiB of the user area) kept in the meter before ours replaces it: refreshed,
/// since a stock update may have changed it.
fn keep_stock_loader(d: &BootDisk) -> Result<(), String> {
    keep_file(&d.keep.join(STOCK_LOADER), &read_at(&d.disk, 0, BACKUP_LEN)?)
        .map_err(|e| format!("cannot keep a copy of the stock loader: {e}"))
}

/// Writes `data` to `path` whole ([`crate::fsio::write_atomic`]), so a good copy is never half overwritten; read back
/// before anything else is written.
fn keep_file(path: &Path, data: &[u8]) -> Result<(), String> {
    #[cfg(test)]
    if tests::strike(path, 0, data.len(), |_| ())? {
        return read_back(path, 0, data);
    }
    crate::fsio::write_atomic(path, data).map_err(|e| format!("{}: {e}", path.display()))?;
    read_back(path, 0, data)
}

/// The flags at the recovery slot (`on`: the boot-recovery command at the start of misc, the p6 magic broken) or at the
/// stock (misc cleared, "ANDROID!" back). The magic breaks last and comes back first: broken without the command it
/// leaves the stock loader nothing to start. The zero belongs to the command: the loader compares it whole, and what
/// it clears itself it fills with 0xff.
fn set_flags(d: &BootDisk, on: bool) -> Result<(), String> {
    // a second command at 16 KiB, where the stock loader does not look, goes
    if read_at(&d.misc, 16 * 1024, 13)? == b"boot-recovery" {
        put(&d.misc, 16 * 1024, &[0; 512])?;
    }
    if on {
        put(&d.misc, 0, b"boot-recovery\0")?;
        put(&d.boot, 0, b"OPEN858!")
    } else {
        put(&d.boot, 0, b"ANDROID!")?;
        put(&d.misc, 0, &[0; 512])
    }
}

/// Whether the flags send the stock loader to the recovery slot: the command in misc, or the broken p6 magic.
fn flags_on(d: &BootDisk) -> Result<bool, String> {
    Ok(read_at(&d.misc, 0, 13)? == b"boot-recovery" || read_at(&d.boot, 0, 8)? == b"OPEN858!")
}

/// The flags are written in place: p6 must hold the stock boot image.
fn flags_can_change(d: &BootDisk) -> Result<(), String> {
    match &read_at(&d.boot, 0, 8)?[..] {
        b"ANDROID!" | b"OPEN858!" => Ok(()),
        _ => Err(format!("{} holds no stock boot image", d.boot.display())),
    }
}

/// The loader at sector 16 of `disk`, if any, checked as the boot ROM checks it.
fn loader_on(disk: &Path) -> Result<Option<Loader>, String> {
    Ok(loader_in(&read_fresh(disk, LOADER_AT, LOADER_MAX)?))
}

/// Fails unless `path` holds `data` at `off`.
fn read_back(path: &Path, off: usize, data: &[u8]) -> Result<(), String> {
    if holds(path, off, data) {
        Ok(())
    } else {
        Err(format!("{}: it reads back wrong", path.display()))
    }
}

/// Whether `path` holds `data` at `off`, read from the eMMC itself.
fn holds(path: &Path, off: usize, data: &[u8]) -> bool {
    read_fresh(path, off, data.len()).is_ok_and(|b| b == data)
}

/// Reads like `read_at`, but from the eMMC itself: the page cache's copy of the range is dropped first, so a read-back
/// sees what was written, not what was meant to be.
fn read_fresh(path: &Path, off: usize, len: usize) -> Result<Vec<u8>, String> {
    if let Ok(f) = std::fs::File::open(path) {
        use std::os::fd::AsRawFd;
        // SAFETY: a plain advice call on a descriptor we own; its result does not matter
        unsafe { libc::posix_fadvise(f.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED) };
    }
    read_at(path, off, len)
}

fn read_at(path: &Path, off: usize, len: usize) -> Result<Vec<u8>, String> {
    let mut buf = vec![0u8; len];
    std::fs::File::open(path)
        .and_then(|mut f| {
            f.seek(SeekFrom::Start(off as u64))?;
            f.read_exact(&mut buf)
        })
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(buf)
}

/// Writes `data` at `off` of a partition or the whole device (never truncating it), and waits until it is there.
fn write_at(path: &Path, off: usize, data: &[u8]) -> Result<(), String> {
    std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .and_then(|mut f| {
            f.seek(SeekFrom::Start(off as u64))?;
            #[cfg(test)]
            if tests::strike(path, off, data.len(), |part| f.write_all(&data[..part]).unwrap())
                .map_err(std::io::Error::other)?
            {
                return Ok(());
            }
            f.write_all(data)?;
            f.sync_all()
        })
        .map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A meter made of files in a fresh folder: a 6 MiB "eMMC" with a partition table in sectors 0 and 1, the stock
    /// loader at sector 16 and in its spare place, other data around them, p6 with the stock boot image's magic, a
    /// cleared misc, an OpenDM858 image in the slot, and our loader kept in the meter, as the install leaves it.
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
            for place in [LOADER_AT, SPARE_AT] {
                disk[place..place + PLACE_LEN].copy_from_slice(&stock());
            }
            std::fs::write(&d.disk, &disk).unwrap();
            let mut boot = pattern(8 * 1024, 2);
            boot[0..8].copy_from_slice(b"ANDROID!");
            std::fs::write(&d.boot, &boot).unwrap();
            std::fs::write(&d.misc, vec![0u8; 32 * 1024]).unwrap();
            let mut slot = vec![0u8; 1024 * 1024];
            slot[..64 * 1024].copy_from_slice(&image_before());
            std::fs::write(&d.recovery, slot).unwrap();
            std::fs::write(d.keep.join(OUR_LOADER), ours()).unwrap();
            Self { d, root }
        }

        /// The four places a switch or an update writes, to compare.
        fn state(&self) -> (Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>) {
            let read = |p: &Path| std::fs::read(p).unwrap();
            (read(&self.d.disk), read(&self.d.boot), read(&self.d.misc), read(&self.d.recovery))
        }

        /// The whole file of our loader from sector 16 on, over the stock loader's spare copy, and the flags set, with
        /// no copy of the stock loader in the meter; returns the stock loader's backup.
        fn installed_whole(&self) -> Vec<u8> {
            let backup = std::fs::read(&self.d.disk).unwrap()[..BACKUP_LEN].to_vec();
            write_at(&self.d.disk, LOADER_AT, &ours()).unwrap();
            set_flags(&self.d, true).unwrap();
            backup
        }

        /// The same meter with that backup in it.
        fn installed_with_a_backup(&self) -> Vec<u8> {
            let backup = self.installed_whole();
            std::fs::write(self.d.keep.join(STOCK_LOADER), &backup).unwrap();
            backup
        }

        /// A package installed on it.
        fn install(&self, pkg: &Path) -> Result<String, String> {
            install_package_on(&self.d, pkg, &self.root.join("tmp"), &no_sticks)
        }

        /// The user area with the stock's bytes, but for our loader's `file` at sector 16.
        fn disk_with(&self, backup: &[u8], file: &[u8]) -> Vec<u8> {
            let mut disk = self.state().0;
            disk[..BACKUP_LEN].copy_from_slice(backup);
            disk[LOADER_AT..LOADER_AT + PLACE_LEN].copy_from_slice(&file[..PLACE_LEN]);
            disk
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
        let sum =
            (0..len).step_by(4).fold(0u32, |t, i| t.wrapping_add(u32::from_le_bytes(b[i..i + 4].try_into().unwrap())));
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

    /// The one in the slot before.
    fn image_before() -> Vec<u8> {
        let mut b = image();
        b[4096..].copy_from_slice(&pattern(60 * 1024, 6));
        b
    }

    /// A boot image with its initramfs at `ramdisk`.
    fn image_at(ramdisk: u32) -> Vec<u8> {
        let mut b = pattern(64 * 1024, 5);
        b[0..64].fill(0);
        b[0..8].copy_from_slice(b"ANDROID!");
        for (at, v) in
            [(8, 0x8000u32), (12, 0x4200_0000), (16, 0x6000), (20, ramdisk), (24, 0x800), (28, 0x4300_0000), (36, 2048)]
        {
            b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
        b
    }

    /// Our falcon loader's header (a mainline U-Boot SPL), and a body: long enough to reach past the spare place.
    fn ours() -> Vec<u8> {
        let mut b = pattern(200 * 1024, 4);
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

    /// Asked before every write, for src/install/fuzz-installs.py: logs the write in the file FUZZ_LOG names, and when
    /// it is the one FUZZ_CUT counts to, lets the first FUZZ_FRAC of it land (whole sectors); then the power is gone
    /// (FUZZ_MODE `cut`), the write fails (`eio`), or it says that it went through (`lie`: true).
    pub(super) fn strike(path: &Path, off: usize, len: usize, land: impl FnOnce(usize)) -> Result<bool, String> {
        static WRITES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let var = |name| std::env::var(name).unwrap_or_default();
        let log = var("FUZZ_LOG");
        if log.is_empty() {
            return Ok(false);
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let mut log = std::fs::OpenOptions::new().create(true).append(true).open(log).unwrap();
        writeln!(log, "{name} @{off} {len}").unwrap();
        let n = 1 + WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if var("FUZZ_CUT").parse() != Ok(n) {
            return Ok(false);
        }
        land((len as f64 * var("FUZZ_FRAC").parse::<f64>().unwrap()) as usize / 512 * 512);
        match var("FUZZ_MODE").as_str() {
            "cut" => std::process::exit(9),
            "lie" => Ok(true),
            _ => Err(format!("{name}: Input/output error")),
        }
    }

    /// One operation of src/install/fuzz-installs.py on its fake meter, by this very code: FUZZ_OP is the update to
    /// install, or the system to start with (`us`, `stock`), in the meter's folder FUZZ_ROOT.
    #[test]
    #[ignore = "a step of src/install/fuzz-installs.py"]
    fn fuzz_step() {
        let root = PathBuf::from(std::env::var("FUZZ_ROOT").unwrap());
        let d = BootDisk {
            disk: root.join("mmcblk0"),
            boot: root.join("mmcblk0p6"),
            misc: root.join("mmcblk0p9"),
            recovery: root.join("mmcblk0p10"),
            keep: root.join("data/opendm858"),
            udisk: root.join("udisk"),
        };
        let sticks = || vec![root.join("media_rw/stick")];
        let done = match std::env::var("FUZZ_OP").unwrap().as_str() {
            "us" => switch(&d, true, &sticks),
            "stock" => switch(&d, false, &sticks),
            update => install_package_on(&d, Path::new(update), &root.join("tmp/update"), &sticks),
        };
        if let Err(e) = done {
            panic!("{e}");
        }
    }

    #[test]
    fn a_round_trip_brings_the_stock_back_byte_for_byte() {
        let m = Meter::new("round-trip");
        let before = m.state();
        assert!(!boots_opendm858(&m.d));
        assert_eq!(switch(&m.d, true, &no_sticks).unwrap(), "OpenDM858");
        // the stock loader was kept before ours went in
        assert_eq!(std::fs::read(m.d.keep.join(STOCK_LOADER)).unwrap(), before.0[..BACKUP_LEN]);
        let (disk, boot, misc, _) = m.state();
        assert!(disk == m.disk_with(&before.0[..BACKUP_LEN], &ours()), "sector 16's place and nothing else");
        assert_eq!(&boot[..8], b"OPEN858!");
        assert_eq!(&misc[..14], b"boot-recovery\0");
        assert_eq!(misc[14..], before.2[14..], "one command, and nothing else in misc");
        assert!(boots_opendm858(&m.d));
        // and back: every byte as it was
        let what = switch(&m.d, false, &no_sticks).unwrap();
        assert!(what.starts_with("Stock (loader from"), "{what}");
        assert_eq!(m.state(), before);
        assert!(!boots_opendm858(&m.d));
        // without the copy in the meter: from its spare place on the eMMC
        switch(&m.d, true, &no_sticks).unwrap();
        std::fs::remove_file(m.d.keep.join(STOCK_LOADER)).unwrap();
        switch(&m.d, false, &no_sticks).unwrap();
        assert_eq!(m.state(), before);
    }

    #[test]
    fn the_command_in_misc_ends_with_its_zero() {
        let m = Meter::new("command");
        std::fs::write(&m.d.misc, vec![0xff; 32 * 1024]).unwrap();
        switch(&m.d, true, &no_sticks).unwrap();
        assert_eq!(&m.state().2[..15], b"boot-recovery\0\xff");
    }

    #[test]
    fn a_second_command_in_misc_goes() {
        let m = Meter::new("second-command");
        for on in [true, false] {
            write_at(&m.d.misc, 16 * 1024, b"boot-recovery").unwrap();
            switch(&m.d, on, &no_sticks).unwrap();
            assert!(m.state().2[14..].iter().all(|&b| b == 0));
        }
    }

    #[test]
    fn a_meter_the_gel_installed_comes_back_with_the_backup_from_its_stick() {
        let m = Meter::new("gel");
        let before = m.state();
        let backup = m.installed_whole();
        // our loader with the flags cleared: it boots OpenDM858 all the same, and says so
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
        let mut wrong = m.installed_whole();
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
        let mut backup = m.installed_whole();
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
        let (disk, boot, misc, _) = m.state();
        assert_eq!(disk, disk_before);
        assert_eq!(&boot[..8], b"ANDROID!");
        assert!(misc.iter().all(|&b| b == 0));
        assert!(!boots_opendm858(&m.d));
    }

    #[test]
    fn switching_to_opendm858_needs_our_loader_and_a_copy_of_the_stock_one() {
        let m = Meter::new("needs");
        let before = m.state();
        // our loader kept wrong, or not at all
        std::fs::write(m.d.keep.join(OUR_LOADER), stock()).unwrap();
        let e = switch(&m.d, true, &no_sticks).unwrap_err();
        assert!(e.ends_with("not the OpenDM858 loader"), "{e}");
        std::fs::remove_file(m.d.keep.join(OUR_LOADER)).unwrap();
        let e = switch(&m.d, true, &no_sticks).unwrap_err();
        assert!(e.starts_with("no ") && e.contains(OUR_LOADER), "{e}");
        // the stock loader cannot be kept (something in the way of its copy): ours does not go in
        std::fs::write(m.d.keep.join(OUR_LOADER), ours()).unwrap();
        std::fs::create_dir_all(m.d.keep.join(format!("{STOCK_LOADER}.new"))).unwrap();
        let e = switch(&m.d, true, &no_sticks).unwrap_err();
        assert!(e.starts_with("cannot keep a copy of the stock loader"), "{e}");
        assert_eq!(m.state(), before);
    }

    #[test]
    fn switching_to_opendm858_needs_its_image_in_the_slot() {
        let m = Meter::new("empty-slot");
        write_at(&m.d.recovery, 0, &[0; 512]).unwrap();
        let before = m.state();
        let e = switch(&m.d, true, &no_sticks).unwrap_err();
        assert!(e.ends_with("holds no image to start: install an update first"), "{e}");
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
        let packed =
            std::process::Command::new("tar").arg("-czf").arg(&pkg).arg("-C").arg(&dir).arg("tools").status().unwrap();
        assert!(packed.success());
        pkg
    }

    fn slot(m: &Meter) -> Vec<u8> {
        std::fs::read(&m.d.recovery).unwrap()[..64 * 1024].to_vec()
    }

    #[test]
    fn an_update_brings_its_loader_when_ours_is_at_sector_16() {
        let m = Meter::new("update-ours");
        let backup = m.installed_with_a_backup();
        for name in LEFTOVERS {
            std::fs::write(m.d.keep.join(name), b"old").unwrap();
        }
        let flags = (m.state().1, m.state().2);
        let pkg = gel(&m, &image(), Some(&ours_next()));
        let msg = m.install(&pkg).unwrap();
        assert!(msg.ends_with("new loader"), "{msg}");
        let (disk, boot, misc, _) = m.state();
        assert!(disk == m.disk_with(&backup, &ours_next()), "sector 16's place; the rest is the stock's again");
        assert_eq!((boot, misc), flags);
        assert_eq!(slot(&m), image());
        assert_eq!(std::fs::read(m.d.keep.join(OUR_LOADER)).unwrap(), ours_next(), "the whole file, for FEL boots");
        assert!(LEFTOVERS.iter().all(|name| !m.d.keep.join(name).exists()));
        // the same again: nothing differs
        let before = m.state();
        let msg = m.install(&pkg).unwrap();
        assert!(!msg.ends_with("new loader"), "{msg}");
        assert_eq!(m.state(), before);
    }

    #[test]
    fn an_update_without_a_stock_loader_to_stand_in_writes_nothing() {
        let m = Meter::new("update-no-stock");
        let backup = m.installed_whole();
        let before = (m.state(), std::fs::read(m.d.keep.join(OUR_LOADER)).unwrap());
        let pkg = gel(&m, &image(), Some(&ours_next()));
        let e = m.install(&pkg).unwrap_err();
        assert!(e.starts_with("no stock loader backup: plug in the install stick"), "{e}");
        assert!((m.state(), std::fs::read(m.d.keep.join(OUR_LOADER)).unwrap()) == before);
        // with the stick it goes in
        let stick = m.stick(&[(STOCK_LOADER, &backup)]);
        install_package_on(&m.d, &pkg, &m.root.join("tmp"), &|| vec![stick.clone()]).unwrap();
        assert!(m.state().0 == m.disk_with(&backup, &ours_next()));
        assert_eq!(slot(&m), image());
    }

    #[test]
    fn a_write_that_fails_leaves_the_version_before() {
        let m = Meter::new("update-fails");
        let backup = m.installed_with_a_backup();
        let pkg = gel(&m, &image(), Some(&ours_next()));
        // a file that refuses writes stands in for the failing eMMC (root writes it anyway)
        // SAFETY: geteuid has no arguments and cannot fail
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let read_only = |p: &Path, on: bool| {
            let mut rights = std::fs::metadata(p).unwrap().permissions();
            rights.set_readonly(on);
            std::fs::set_permissions(p, rights).unwrap();
        };
        // the loader's place, then the slot: the system before starts as it did
        let before = m.state();
        for (place, disk) in [(&m.d.disk, before.0.clone()), (&m.d.recovery, m.disk_with(&backup, &ours()))] {
            read_only(place, true);
            let e = m.install(&pkg).unwrap_err();
            read_only(place, false);
            assert!(e.starts_with("nothing installed: "), "{e}");
            assert!(m.state() == (disk, before.1.clone(), before.2.clone(), before.3.clone()));
        }
    }

    #[test]
    fn an_update_leaves_the_stock_loader_and_keeps_its_own() {
        let m = Meter::new("update-stock");
        let (disk_before, ..) = m.state();
        let pkg = gel(&m, &image(), Some(&ours_next()));
        m.install(&pkg).unwrap();
        assert_eq!(m.state().0, disk_before);
        assert_eq!(slot(&m), image());
        assert_eq!(std::fs::read(m.d.keep.join(OUR_LOADER)).unwrap(), ours_next());
    }

    #[test]
    fn an_update_whose_loader_is_not_ours_writes_nothing() {
        let m = Meter::new("update-wrong-loader");
        let before = (m.state(), std::fs::read(m.d.keep.join(OUR_LOADER)).unwrap());
        let pkg = gel(&m, &image(), Some(&stock()));
        let e = m.install(&pkg).unwrap_err();
        assert!(e.ends_with("is not the OpenDM858 loader"), "{e}");
        assert!((m.state(), std::fs::read(m.d.keep.join(OUR_LOADER)).unwrap()) == before);
    }

    #[test]
    fn a_bare_image_takes_the_loader_next_to_it() {
        let m = Meter::new("update-bare");
        let (disk_before, ..) = m.state();
        let dir = m.root.join("release");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("opendm858-boot.img"), image()).unwrap();
        std::fs::write(dir.join(OUR_LOADER), ours_next()).unwrap();
        m.install(&dir.join("opendm858-boot.img")).unwrap();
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
        m.installed_with_a_backup();
        let before = m.state();
        let mut damaged = ours_next();
        damaged[10000] ^= 1;
        let pkg = gel(&m, &image(), Some(&damaged));
        let e = m.install(&pkg).unwrap_err();
        assert!(e.ends_with("is not the OpenDM858 loader"), "{e}");
        assert!(m.state() == before);
    }

    #[test]
    fn an_update_mends_a_torn_loader_at_sector_16() {
        let m = Meter::new("update-torn");
        let backup = m.installed_with_a_backup();
        write_at(&m.d.disk, LOADER_AT, &torn()).unwrap();
        let pkg = gel(&m, &image(), Some(&ours_next()));
        m.install(&pkg).unwrap();
        assert!(m.state().0 == m.disk_with(&backup, &ours_next()));
    }

    #[test]
    fn boot_default_off_mends_a_torn_loader_too() {
        let m = Meter::new("off-torn");
        let backup = m.installed_whole();
        write_at(&m.d.disk, LOADER_AT, &torn()).unwrap();
        let stick = m.stick(&[(STOCK_LOADER, &backup)]);
        switch(&m.d, false, &|| vec![stick.clone()]).unwrap();
        assert_eq!(loader_on(&m.d.disk).unwrap(), Some(Loader::Stock));
    }

    #[test]
    fn an_image_the_loader_would_not_boot_needs_its_own() {
        let m = Meter::new("update-bounds");
        m.installed_with_a_backup();
        let before = m.state();
        let dir = m.root.join("release");
        std::fs::create_dir_all(&dir).unwrap();
        // the initramfs above what our loader takes: refused without its loader
        let img = dir.join("opendm858-boot.img");
        std::fs::write(&img, image_at(0x4A40_0000)).unwrap();
        let e = m.install(&img).unwrap_err();
        assert!(e.contains("does not boot this image"), "{e}");
        assert!(m.state() == before);
        // inside them it goes in, and the loader that is there stays
        std::fs::write(&img, image()).unwrap();
        m.install(&img).unwrap();
        assert_eq!(slot(&m), image());
        assert_eq!(m.state().0[LOADER_AT..LOADER_AT + PLACE_LEN], ours()[..PLACE_LEN]);
        assert!(
            falcon_takes(&image()) && !falcon_takes(&image_at(0x4A40_0000)) && !falcon_takes(&image_at(0x4340_0800))
        );
    }
}
