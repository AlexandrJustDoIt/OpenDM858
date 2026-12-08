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
//! MBR in sector 0, the first extended record in sector 1) stays as it is, whatever the file holds there. Before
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
/// The copy of our loader the installs keep in the meter.
const OUR_LOADER: &str = "u-boot-sunxi-with-spl.bin";

/// A loader, by what its first bytes say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Loader {
    /// Ours: a mainline U-Boot SPL ("eGON.BT0" at 4, "SPL" at 0x14).
    Ours,
    /// Another sunxi loader: the stock boot0 ("eGON.BT0" at 4, its header's length at 0x14).
    Stock,
}

/// The loader `head` starts with, if any.
fn loader_in(head: &[u8]) -> Option<Loader> {
    if head.len() < 0x18 || &head[4..12] != b"eGON.BT0" {
        return None;
    }
    Some(if &head[0x14..0x17] == b"SPL" { Loader::Ours } else { Loader::Stock })
}

/// Where the boot choice lives: the eMMC's user area (its loader), the stock boot image (p6), misc (p9), the folder
/// in the meter that keeps the two loaders, and the folder earlier versions put a stock loader backup in.
pub(super) struct BootDisk {
    pub disk: PathBuf,
    pub boot: PathBuf,
    pub misc: PathBuf,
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
fn to_opendm858(d: &BootDisk, now: Option<Loader>) -> Result<String, String> {
    let path = d.keep.join(OUR_LOADER);
    let ours = std::fs::read(&path).map_err(|_| format!("no {} (the install keeps one)", path.display()))?;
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

/// With our loader at sector 16: the stock loader from a backup, then the flags. Stopped half way, the stock loader
/// boots OpenDM858 by the flags. With the stock loader there already: the flags alone.
fn to_stock(d: &BootDisk, now: Option<Loader>, sticks: &dyn Fn() -> Vec<PathBuf>) -> Result<String, String> {
    let mut what = "Stock".to_string();
    if now == Some(Loader::Ours) {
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
fn keep_file(path: &Path, data: &[u8]) -> Result<(), String> {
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

/// The loader at sector 16 of `disk`, if any.
fn loader_on(disk: &Path) -> Result<Option<Loader>, String> {
    let head = read_at(disk, LOADER_AT as u64, 0x20).map_err(|e| format!("{}: {e}", disk.display()))?;
    Ok(loader_in(&head))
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
            std::fs::write(d.keep.join(OUR_LOADER), ours()).unwrap();
            Self { d, root }
        }

        /// The three places a switch writes, to compare.
        fn state(&self) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
            (std::fs::read(&self.d.disk).unwrap(), std::fs::read(&self.d.boot).unwrap(), std::fs::read(&self.d.misc).unwrap())
        }

        /// As the GEL install of 0.0.1 and 0.0.2 left it: our loader at sector 16, the flags set, and the stock
        /// loader's backup only on the stick; returns that backup.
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
        b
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
}
