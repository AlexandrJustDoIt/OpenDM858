// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The USB stick: whether one is in, what it is called and how much room it has - for the curtain's tile and pane,
//! and for the screenshots and the logs, which go to a stick and nowhere else (nothing of them is written to the
//! meter's own storage).
//!
//! On the meter a thread looks every two seconds ([`Usb::watch`]): a stick that appears is mounted at [`MOUNT`]
//! (FAT), one that was ejected stays unmounted until it is pulled and put in again, one that was pulled without that
//! is let go of, also when it is back before the next look, and one that cannot be mounted is tried once and said to
//! be unreadable. Mounting and unmounting are processes that take their time, so the screen's thread only reads what
//! the watcher found. In scripts and tests a folder stands in for the stick ([`Usb::put`]).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Where a stick is mounted.
pub const MOUNT: &str = "/mnt/usb";
/// The devices a stick shows up as, the first partition before the bare disk.
const DEVICES: [&str; 6] = ["/dev/sda1", "/dev/sda", "/dev/sdb1", "/dev/sdb", "/dev/sdc1", "/dev/sdc"];
/// The folder on the stick the meter writes into.
const FOLDER: &str = "OpenDM858";

/// A stick that is in and mounted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stick {
    /// where it is mounted
    pub root: PathBuf,
    /// its volume's name; none for a stick without one
    pub name: String,
    /// bytes free, and in all
    pub free: u64,
    pub total: u64,
}

impl Stick {
    /// The folder for one kind of file (`screenshots`, `logs`), made if it is not there.
    pub fn folder(&self, kind: &str) -> std::io::Result<PathBuf> {
        let dir = self.root.join(FOLDER).join(kind);
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    /// What it is called where it has to be called something: its name, or "USB stick".
    pub fn title(&self) -> &str {
        if self.name.is_empty() {
            "USB stick"
        } else {
            &self.name
        }
    }

    /// `KINGSTON, 14.2 GB free`, and for one without a name `14.2 GB free`.
    pub fn named_free_text(&self) -> String {
        if self.name.is_empty() {
            self.free_text()
        } else {
            format!("{}, {}", self.name, self.free_text())
        }
    }

    /// `14.2 GB free`
    pub fn free_text(&self) -> String {
        format!("{} free", super::bytes_text(self.free))
    }

    /// `14.2 GB of 16 GB`
    pub fn room_text(&self) -> String {
        format!("{} of {}", super::bytes_text(self.free), super::bytes_text(self.total))
    }
}

/// A device in the socket, and the kernel's number of its disk: another one each time a stick is put in.
#[derive(Clone, PartialEq, Eq)]
struct Device {
    path: &'static str,
    disk: String,
}

impl Device {
    /// The one at `path`, if there is one.
    fn at(path: &'static str) -> Option<Self> {
        let name = path.trim_start_matches("/dev/").trim_end_matches('1');
        let disk = || std::fs::read_to_string(format!("/sys/block/{name}/diskseq")).unwrap_or_default();
        Path::new(path).exists().then(|| Self { path, disk: disk() })
    }
}

#[derive(Default)]
struct Found {
    stick: Option<Stick>,
    /// the device in the socket, mounted or not
    device: Option<Device>,
    /// it was ejected: left unmounted until it is pulled
    ejected: bool,
    /// it could not be mounted (no FAT on it): not tried again until it is pulled
    unreadable: bool,
}

/// The stick as the watcher, or a script, has it.
#[derive(Clone, Default)]
pub struct Usb {
    found: Arc<Mutex<Found>>,
    /// a thread watches the socket (the meter); otherwise only [`Usb::put`] changes anything
    watched: bool,
}

impl Usb {
    /// Starts the thread that watches for a stick.
    pub fn watch() -> Self {
        let usb = Self { found: Arc::default(), watched: true };
        let found = Arc::clone(&usb.found);
        let _ = std::thread::Builder::new().name("usb".into()).spawn(move || loop {
            look(&found);
            std::thread::sleep(Duration::from_secs(2));
        });
        usb
    }

    /// The stick that is in, if one is.
    pub fn stick(&self) -> Option<Stick> {
        self.lock().stick.clone()
    }

    /// A folder as the stick, or none (scripts and tests; refused where a thread watches the real socket).
    pub fn put(&self, stick: Option<Stick>) -> Result<(), String> {
        if self.watched {
            return Err("usb: the meter watches its own socket".into());
        }
        let mut f = self.lock();
        f.ejected = false;
        f.stick = stick;
        Ok(())
    }

    /// A stick is in that could not be mounted.
    pub fn unreadable(&self) -> bool {
        self.lock().unreadable
    }

    /// Ejects the stick: what is still to be written goes out and it is unmounted, so it can be pulled. Takes as long
    /// as the writing does - not for the screen's thread, which is not kept from reading the stick meanwhile either:
    /// the stick is taken out of sight first, then unmounted.
    pub fn eject(&self) -> Result<(), String> {
        let stick = {
            let mut f = self.lock();
            let Some(stick) = f.stick.take() else { return Err("No USB stick".into()) };
            f.ejected = true;
            stick
        };
        if self.watched {
            if let Err(e) = unmount(&stick.root) {
                let mut f = self.lock();
                f.ejected = false;
                f.stick = Some(stick);
                return Err(e);
            }
        }
        Ok(())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Found> {
        self.found.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// One look of the watcher: what is in the socket, mounted when it is new, measured when it is mounted.
fn look(found: &Mutex<Found>) {
    let (was, ejected, unreadable) = {
        let f = found.lock().unwrap_or_else(|e| e.into_inner());
        (f.device.clone(), f.ejected, f.unreadable)
    };
    // the one that is mounted stays the one while it is in, whatever else comes
    let device = was
        .clone()
        .filter(|w| is_mounted(MOUNT) && Device::at(w.path).as_ref() == Some(w))
        .or_else(|| DEVICES.into_iter().find_map(Device::at));
    let same = was == device && device.is_some();
    // pulled: what it left mounted goes, from under a log that still has its file open too
    if was.is_some() && !same && is_mounted(MOUNT) {
        let _ = std::process::Command::new("umount").args(["-l", MOUNT]).status();
    }
    let mut failed = unreadable && same;
    let stick = match &device {
        None => None,
        // ejected, or tried and not readable: left alone until it is pulled
        Some(_) if same && (ejected || unreadable) => None,
        Some(dev) => {
            if !is_mounted(MOUNT) {
                let _ = std::fs::create_dir_all(MOUNT);
                failed = !mount(dev.path);
            }
            is_mounted(MOUNT).then(|| {
                let (free, total) = room(Path::new(MOUNT)).unwrap_or((0, 0));
                Stick { root: MOUNT.into(), name: label(dev.path), free, total }
            })
        }
    };
    let mut f = found.lock().unwrap_or_else(|e| e.into_inner());
    // (an eject that began during this look stands: its stick is not put back)
    let ejected_meanwhile = f.ejected && !ejected;
    f.ejected = (ejected && same) || ejected_meanwhile;
    f.unreadable = failed && stick.is_none();
    f.device = device;
    f.stick = if ejected_meanwhile { None } else { stick };
}

/// Mounts `device` at [`MOUNT`] as FAT; what `mount` has to say about a stick it cannot read is not the log's.
fn mount(device: &str) -> bool {
    let run = std::process::Command::new("mount")
        .args(["-t", "vfat", device, MOUNT])
        .stderr(std::process::Stdio::null())
        .status();
    run.is_ok_and(|s| s.success())
}

/// Something is mounted at `at`.
fn is_mounted(at: &str) -> bool {
    std::fs::read_to_string("/proc/mounts").is_ok_and(|m| m.lines().any(|l| l.split_whitespace().nth(1) == Some(at)))
}

/// What is to be written goes out, then the mount goes.
fn unmount(at: &Path) -> Result<(), String> {
    let _ = std::process::Command::new("sync").status();
    match std::process::Command::new("umount").arg(at).status() {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("USB stick: it is in use ({s})")),
        Err(e) => Err(format!("USB stick: umount: {e}")),
    }
}

/// The volume's name, as `blkid` reads it; none for a stick without one.
fn label(device: &str) -> String {
    let out = std::process::Command::new("blkid").args(["-s", "LABEL", "-o", "value", device]).output();
    let text = out.ok().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    label_of(&text).unwrap_or_default()
}

/// The label in what `blkid` printed. The meter's (BusyBox) prints its whole line whatever it is asked for -
/// `/dev/sda1: LABEL="KINGSTON" UUID="1234-ABCD" TYPE="vfat"`, the label left out where there is none - and
/// util-linux's the value alone. FAT's own word for no label is none either.
fn label_of(text: &str) -> Option<String> {
    let line = text.lines().next()?.trim();
    let name = if let Some(at) = line.find(" LABEL=\"").map(|i| i + 1).or(line.starts_with("LABEL=\"").then_some(0)) {
        line[at + "LABEL=\"".len()..].split('"').next()?
    } else if line.contains('=') {
        return None;
    } else {
        line
    };
    let name = name.trim();
    (!name.is_empty() && name != "NO NAME").then(|| name.to_string())
}

/// The bytes free and in all of the file system at `at`.
#[cfg(target_os = "linux")]
pub fn room(at: &Path) -> Option<(u64, u64)> {
    crate::sys::room(at)
}

#[cfg(not(target_os = "linux"))]
pub fn room(_at: &Path) -> Option<(u64, u64)> {
    None
}

/// A stick mounted now, if one is in and the watcher has not got to it yet: for an install that looks for its file.
pub fn mount_now() -> bool {
    if !is_mounted(MOUNT) {
        let _ = std::fs::create_dir_all(MOUNT);
        for dev in DEVICES {
            if Path::new(dev).exists() && mount(dev) {
                break;
            }
        }
    }
    is_mounted(MOUNT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_as_a_person_says_them() {
        use super::super::bytes_text;
        assert_eq!(bytes_text(14_200_000_000), "14.2 GB");
        assert_eq!(bytes_text(16_000_000_000), "16 GB");
        assert_eq!(bytes_text(512_000_000), "512 MB");
        assert_eq!(bytes_text(1_450_000_000), "1.4 GB");
        assert_eq!(bytes_text(128_000_000_000), "128 GB");
        assert_eq!(bytes_text(3_400_000), "3.4 MB");
        assert_eq!(bytes_text(999_960), "1 MB", "a figure that rounds to 1000 is the next unit's");
        assert_eq!(bytes_text(999), "999 bytes");
        let s = Stick { root: "/x".into(), name: "KINGSTON".into(), free: 14_200_000_000, total: 16_000_000_000 };
        assert_eq!((s.free_text(), s.room_text()), ("14.2 GB free".into(), "14.2 GB of 16 GB".into()));
        assert_eq!((s.title(), s.named_free_text()), ("KINGSTON", "KINGSTON, 14.2 GB free".into()));
        // a stick without a name is not given one where its room says enough
        let unnamed = Stick { name: String::new(), ..s };
        assert_eq!((unnamed.title(), unnamed.named_free_text()), ("USB stick", "14.2 GB free".into()));
    }

    #[test]
    fn a_sticks_name_is_its_label_whichever_blkid_says_it() {
        let name = |text: &str| label_of(text);
        // BusyBox: the whole line, with the label or without
        assert_eq!(name("/dev/sda1: LABEL=\"KINGSTON\" UUID=\"1234-ABCD\" TYPE=\"vfat\"\n"), Some("KINGSTON".into()));
        assert_eq!(name("/dev/sda1: LABEL=\"MY STICK\" UUID=\"1234-ABCD\" TYPE=\"vfat\"\n"), Some("MY STICK".into()));
        assert_eq!(name("/dev/sda1: UUID=\"1234-ABCD\" TYPE=\"vfat\"\n"), None);
        assert_eq!(
            name("/dev/sda1: PARTLABEL=\"primary\" UUID=\"1234-ABCD\" TYPE=\"vfat\"\n"),
            None,
            "a partition's label is not the volume's"
        );
        assert_eq!(name("/dev/sda1: LABEL=\"NO NAME\" UUID=\"1234-ABCD\" TYPE=\"vfat\"\n"), None);
        assert_eq!(name("LABEL=\"DATA\" TYPE=\"vfat\"\n"), Some("DATA".into()));
        // util-linux: the value alone
        assert_eq!(name("KINGSTON\n"), Some("KINGSTON".into()));
        assert_eq!(name("\n"), None);
        assert_eq!(name(""), None);
    }

    #[test]
    fn a_folder_stands_in_for_the_stick_and_is_ejected_like_one() {
        let dir = std::env::temp_dir().join(format!("opendm858-usb-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let usb = Usb::default();
        assert_eq!(usb.stick(), None);
        assert_eq!(usb.eject(), Err("No USB stick".into()));
        let stick = Stick { root: dir.clone(), name: "TEST".into(), free: 5, total: 9 };
        usb.put(Some(stick.clone())).unwrap();
        assert_eq!(usb.stick(), Some(stick.clone()));
        // its folders are made as they are asked for
        let shots = stick.folder("screenshots").unwrap();
        assert!(shots.is_dir() && shots.ends_with("OpenDM858/screenshots"));
        // ejected: gone for the meter (nothing is unmounted: it is a folder)
        usb.eject().unwrap();
        assert_eq!(usb.stick(), None);
        usb.put(None).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        // where a thread watches the real socket, a script puts nothing
        let watched = Usb { found: Arc::default(), watched: true };
        assert!(watched.put(None).is_err());
    }
}
