#!/bin/sh
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
# build.sh: pack the DM858's initramfs, the system the meter runs from RAM.
#
#   src/initramfs/build.sh    writes src/initramfs/out/initramfs.cpio.zst
#
# files/ is the meter's file system as it lies there: busybox (shell, grep, coreutils, devmem, ...), the init script and
# its settings, dropbear, wpa_supplicant with iw, chrony, and the USB adapters' firmware. This script adds busybox's
# links, opendm858, the kernel's modules (the display, the Wi-Fi sticks and the USB Ethernet adapters) and two small
# helpers. /init is busybox init: etc/init.d/rcS mounts /proc, /sys, /dev and the meter's partitions, loads the display
# modules (the console shows on the panel until the meter takes it), switches the console to graphics mode and starts
# the meter UI, then the network; a shell is respawned on ttyS0 for debugging.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
src=$(cd "$here/.." && pwd)
meter="$src/app/target/armv7-unknown-linux-musleabihf/release/opendm858"
modules="$src/kernel/out/modules.tar.gz"
out="$here/out"

[ -f "$meter" ] || { echo "build the meter first: (cd src/app/meter && cargo build --release --target armv7-unknown-linux-musleabihf)" >&2; exit 1; }
[ -x "$here/files/bin/busybox" ] || { echo "files/bin/busybox is not executable: the checkout lost its modes" >&2; exit 1; }
[ -f "$modules" ] || { echo "build the kernel first: src/kernel/build.sh" >&2; exit 1; }

# The app must be this tree's. One left from another commit would go out under this version: About names the
# version and the build the app was made from, so a meter would show the old one and be offered the update it
# already has, again and again. A build of this commit with changes on top (-dirty) is fine for a test image;
# release.sh takes a clean one only. The About line is one string in the binary (src/app/meter/src/app/settings.rs).
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$src/app/meter/Cargo.toml" | head -1)
commit=$(git -C "$here" rev-parse --short HEAD 2>/dev/null || echo unknown)
if ! grep -a -q -F "OpenDM858 $version, build $commit" "$meter"; then
	echo "$meter is not this tree's app (OpenDM858 $version, build $commit): it says" \
		"\"$(grep -a -o -m1 'OpenDM858 [0-9][0-9A-Za-z.-]*, build [0-9a-f]*' "$meter" | head -1)\"" >&2
	echo "build it again: (cd src/app/meter && cargo build --release --target armv7-unknown-linux-musleabihf)" >&2
	[ "${OPEN_DM_ANY_APP:-}" = 1 ] || exit 1
	echo "OPEN_DM_ANY_APP=1: packing it anyway" >&2
fi

command -v arm-linux-gnueabihf-gcc >/dev/null 2>&1 || {
	echo "need arm-linux-gnueabihf-gcc (sudo src/setup-host.sh)" >&2; exit 1; }
mkdir -p "$out"
for helper in kdgraphics reboot-efex; do
	if [ ! -x "$out/$helper" ] || [ "$here/$helper.c" -nt "$out/$helper" ]; then
		arm-linux-gnueabihf-gcc -static -O2 -s -o "$out/$helper" "$here/$helper.c"
	fi
done

python3 - "$here/files" "$meter" "$modules" "$out" <<'PY'
import os, subprocess, sys, tarfile

files, meter, modules, out = sys.argv[1:]

S_IFDIR = 0o040000
S_IFLNK = 0o120000
S_IFREG = 0o100000

entries = []  # (name, mode, data_bytes_or_linktarget_str)
dirs = set()

# A folder comes before what lies in it: the kernel's unpacker makes no parents, a file without its folder is silently
# missing.
def add_dir(name):
    if name not in dirs:
        dirs.add(name)
        entries.append((name, S_IFDIR | 0o755, b""))

def add_data(name, data, mode):
    entries.append((name, S_IFREG | mode, data))

def add_file(name, path, mode):
    with open(path, 'rb') as f:
        add_data(name, f.read(), mode)

def add_link(name, target):
    entries.append((name, S_IFLNK | 0o777, target))

# the mount points and the folders that files/ has nothing for, then files/ as it is
for d in ["dev", "proc", "root", "sys", "tmp"]:
    add_dir(d)
for folder, subfolders, names in os.walk(files):
    subfolders.sort()
    at = os.path.relpath(folder, files)
    if at != ".":
        add_dir(at)
    for name in sorted(names):
        path = os.path.join(folder, name)
        add_file(os.path.normpath(os.path.join(at, name)), path, 0o755 if os.access(path, os.X_OK) else 0o644)

# busybox's applets
applets = [
    # shells
    "sh", "ash", "hush", "cttyhack", "setsid", "login", "getty", "sulogin",
    # core utils
    "ls", "cat", "grep", "egrep", "fgrep", "sed", "awk",
    "echo", "printf", "test", "[", "[[",
    "cp", "mv", "rm", "ln", "chmod", "chown", "chgrp", "chattr", "lsattr",
    "mkdir", "rmdir", "mknod", "mkfifo", "mktemp",
    "touch", "stat", "readlink", "realpath", "basename", "dirname",
    "pwd", "which", "whoami", "id", "groups", "logname", "users", "who", "w",
    "date", "hwclock", "cal", "uptime",
    "sync", "uname", "hostname", "hostid",
    "seq", "expr", "true", "false", "yes", "env", "printenv",
    "tee", "xargs", "find", "install",
    # text processing
    "head", "tail", "wc", "sort", "uniq", "cut", "tr", "paste", "comm",
    "fold", "expand", "unexpand", "nl", "tac", "rev",
    "cmp", "diff", "patch",
    # binary/inspect
    "hexdump", "hd", "xxd", "od", "strings", "base64", "md5sum", "sha1sum",
    "sha256sum", "sha512sum", "cksum",
    # archives/compression
    "tar", "cpio", "gzip", "gunzip", "zcat", "bzip2", "bunzip2", "bzcat",
    "xz", "unxz", "xzcat", "lzma", "unlzma", "lzcat", "lzop",
    # editors/pagers/terminal
    "vi", "less", "more", "clear", "reset", "stty", "tty", "mesg", "script",
    # process/system
    "ps", "top", "kill", "killall", "killall5", "pidof", "pgrep", "pkill",
    "nice", "renice", "ionice", "nohup", "timeout", "time", "watch",
    "free", "df", "du", "lsof", "fuser", "sysctl",
    # mount/fs/devices
    "mount", "umount", "losetup", "switch_root", "pivot_root", "chroot",
    "blkid", "findfs", "mdev", "devmem", "fbset", "setconsole", "loadkmap",
    "i2cdetect", "i2cdump", "i2cget", "i2cset", "i2ctransfer",
    # kernel/modules/boot
    "dmesg", "lsmod", "insmod", "rmmod", "modprobe", "modinfo", "depmod",
    "klogd", "syslogd", "logread", "logger",
    # reboot and poweroff are our own (files/sbin)
    "halt",
    # networking
    "ifconfig", "ip", "route", "arp", "netstat", "ping", "ping6",
    "traceroute", "traceroute6", "nslookup", "wget", "nc", "telnet", "telnetd",
    "udhcpc", "udhcpd", "ftpput", "ftpget", "tftp",
    # misc
    "dd", "sleep", "usleep", "taskset", "flock", "run-parts", "start-stop-daemon",
    "setarch", "linux32", "linux64",
]
for a in applets:
    add_link("bin/" + a, "busybox")
# common sbin names
for a in ["init", "getty", "halt", "switch_root",
          "mdev", "syslogd", "klogd", "udhcpc", "ifconfig", "route",
          "modprobe", "insmod", "rmmod", "lsmod", "depmod"]:
    add_link("sbin/" + a, "../bin/busybox")
# init -> busybox init
add_link("init", "bin/busybox")
# reboot and poweroff are our own (files/sbin): the MCU restarts or switches off the whole meter, the panel included, at
# the end of the shutdown (sbin/meter-power); reboot efex resets the SoC alone, as FEL needs
add_link("bin/reboot", "../sbin/reboot")
add_link("bin/poweroff", "../sbin/poweroff")

# the helpers and the app: executable whatever their files say, as the release workflow hands the app from one job to the
# next without its mode
add_file("sbin/kdgraphics", os.path.join(out, "kdgraphics"), 0o755)
add_file("sbin/reboot-efex", os.path.join(out, "reboot-efex"), 0o755)
add_file("opendm858", meter, 0o755)

# Calibration is NOT baked into the image: the files are unique per meter and the init copies
# the unit's own /rigol/data (the stock p15 partition) into /data/opendm858/cal at first boot. The
# app looks there first (src/app/hal/src/dm858/calibration.rs).

# The kernel's modules, all that its build makes, where modprobe looks for them. It is busybox's small one, which reads
# what a module needs and which devices it is for from the modules themselves: no modules.dep, no modules.alias.
with tarfile.open(modules) as t:
    for m in sorted(t.getmembers(), key=lambda m: m.name):
        name = os.path.normpath(m.name)
        if m.isdir() and name != ".":
            add_dir(name)
        elif name.endswith(".ko"):
            add_data(name, t.extractfile(m).read(), 0o644)

def cpio_newc(entries):
    buf = bytearray()
    ino = 1
    for name, mode, data in entries + [("TRAILER!!!", 0, b"")]:
        payload = data.encode() if isinstance(data, str) else data
        n = name.encode() + b"\0"
        hdr = "070701" + "".join("%08x" % v for v in (
            ino, mode, 0, 0, 1, 0, len(payload), 0, 0, 0, 0, len(n), 0
        ))
        buf += hdr.encode() + n
        buf += b"\0" * ((4 - (len(buf) % 4)) % 4)
        buf += payload
        buf += b"\0" * ((4 - (len(buf) % 4)) % 4)
        ino += 1
    return bytes(buf)

# zstd -19: smaller than gzip -9, and the kernel unpacks it faster (CONFIG_RD_ZSTD)
archive = os.path.join(out, "initramfs.cpio.zst")
subprocess.run(["zstd", "-19", "-q", "-f", "-o", archive], input=cpio_newc(entries), check=True)
print(archive, "entries:", len(entries))
PY

ls -lh "$out/initramfs.cpio.zst"
