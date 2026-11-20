#!/bin/sh
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
# initramfs.sh: build the DM858 test initramfs.
#
#   kernel/sunxi/initramfs.sh    writes kernel/sunxi/initramfs.cpio.gz
#
# Contents: busybox (shell, grep, coreutils, devmem, ...), a tiny kdgraphics
# helper, the disp2 fbdev modules, and opendm.  /init is busybox init:
# rcS mounts /proc,/sys,/dev, loads the display modules, shows the boot log on
# the panel for a while, switches fbcon to graphics mode, and starts the meter
# UI; a shell is respawned on ttyS0 for debugging.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
meter="$here/../../meter/target/armv7-unknown-linux-musleabihf/release/opendm"
moddir="$here/out/base/modules"
busybox="$here/src/busybox-armv7l"
kdgraphics="$here/kdgraphics"
out="$here/initramfs.cpio.gz"

[ -f "$meter" ] || { echo "build the meter first: (cd meter && cargo build --release --target armv7-unknown-linux-musleabihf)" >&2; exit 1; }
[ -f "$busybox" ] || { echo "missing $busybox (ARM busybox binary)" >&2; exit 1; }

command -v arm-linux-gnueabihf-gcc >/dev/null 2>&1 || {
	echo "need arm-linux-gnueabihf-gcc (sudo kernel/sunxi/setup-host.sh)" >&2; exit 1; }
if [ ! -x "$kdgraphics" ] || [ "$here/kdgraphics.c" -nt "$kdgraphics" ]; then
	arm-linux-gnueabihf-gcc -static -O2 -o "$kdgraphics" "$here/kdgraphics.c"
fi

python3 - "$meter" "$moddir" "$busybox" "$kdgraphics" "$out" <<'PY'
import gzip, os, stat, sys

meter, moddir, busybox, kdgraphics, out = sys.argv[1:6]

S_IFDIR = 0o040000
S_IFLNK = 0o120000
S_IFREG = 0o100000

entries = []  # (name, mode, data_bytes_or_linktarget_str)

def add_dir(name):
    entries.append((name, S_IFDIR | 0o755, b""))

def add_file(name, path, mode=0o755):
    with open(path, 'rb') as f:
        entries.append((name, S_IFREG | mode, f.read()))

def add_file_data(name, data, mode=0o755):
    if isinstance(data, str):
        data = data.encode()
    entries.append((name, S_IFREG | mode, data))

def add_link(name, target):
    entries.append((name, S_IFLNK | 0o777, target))

# directory tree
for d in ["bin", "sbin", "etc", "etc/init.d", "proc", "sys", "dev", "tmp", "root", "usr", "usr/bin", "usr/sbin"]:
    add_dir(d)

# busybox + applets
add_file("bin/busybox", busybox, 0o755)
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
    "read", "tee", "xargs", "find", "install",
    # text processing
    "head", "tail", "wc", "sort", "uniq", "cut", "tr", "paste", "join", "comm",
    "fold", "fmt", "expand", "unexpand", "nl", "tac", "rev", "column",
    "cmp", "diff", "patch", "sdiff",
    # binary/inspect
    "hexdump", "hd", "xxd", "od", "strings", "base64", "md5sum", "sha1sum",
    "sha256sum", "sha512sum", "cksum", "crc32",
    # archives/compression
    "tar", "cpio", "gzip", "gunzip", "zcat", "bzip2", "bunzip2", "bzcat",
    "xz", "unxz", "xzcat", "lzma", "unlzma", "lzcat", "lzop", "unlzop",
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
    "reboot", "poweroff", "halt",
    # networking
    "ifconfig", "ip", "route", "arp", "netstat", "ping", "ping6",
    "traceroute", "traceroute6", "nslookup", "wget", "nc", "telnet", "telnetd",
    "udhcpc", "udhcpd", "ftpput", "ftpget", "tftp",
    # misc
    "dd", "sleep", "usleep", "taskset", "flock", "run-parts", "start-stop-daemon",
    "setarch", "linux32", "linux64",
]
# de-duplicate while preserving order
seen = set()
unique_applets = []
for a in applets:
    if a not in seen:
        seen.add(a)
        unique_applets.append(a)
applets = unique_applets

for a in applets:
    add_link("bin/" + a, "busybox")
# common sbin names
for a in ["init", "getty", "reboot", "poweroff", "halt", "switch_root",
          "mdev", "syslogd", "klogd", "udhcpc", "ifconfig", "route",
          "modprobe", "insmod", "rmmod", "lsmod", "depmod"]:
    add_link("sbin/" + a, "../bin/busybox")

# init -> busybox init
add_link("init", "bin/busybox")

# inittab: run rcS once, then a login shell on serial; keep init respawning it
inittab = """\
::sysinit:/bin/sh /etc/init.d/rcS
ttyS0::respawn:/bin/sh
::ctrlaltdel:/sbin/reboot
::shutdown:/bin/umount -a -r
"""
add_file_data("etc/inittab", inittab, 0o644)

# profile for a nicer interactive shell
profile = """\
export PATH=/bin:/sbin:/usr/bin:/usr/sbin
export PS1='dm858# '
"""
add_file_data("etc/profile", profile, 0o644)

# rcS: mount, load display, show boot log, hand off to opendm, keep shell alive
rcs = r"""#!/bin/sh
export PATH=/bin:/sbin:/usr/bin:/usr/sbin

mount -t proc proc /proc 2>/dev/null || true
mount -t sysfs sysfs /sys 2>/dev/null || true
mount -t devtmpfs devtmpfs /dev 2>/dev/null || true
mkdir -p /dev/pts /tmp /sys/kernel/debug
mount -t devpts devpts /dev/pts 2>/dev/null || true
mount -t debugfs debugfs /sys/kernel/debug 2>/dev/null || true

# Quiet console for tracing/debugging: suppress kernel debug/info prints on ttyS0.
dmesg -n 1 2>/dev/null || true
echo 1 4 1 7 > /proc/sys/kernel/printk 2>/dev/null || true

# fallback device nodes if devtmpfs is unavailable
[ -c /dev/console ] || mknod -m 600 /dev/console c 5 1
[ -c /dev/null ]    || mknod -m 666 /dev/null    c 1 3
[ -c /dev/ttyS0 ]   || mknod -m 666 /dev/ttyS0   c 4 64
[ -c /dev/tty0 ]    || mknod -m 666 /dev/tty0    c 4 0
[ -c /dev/fb0 ]     || mknod -m 666 /dev/fb0     c 29 0

echo "opendm init: loading display modules"
insmod /cfbfillrect.ko 2>/dev/null || true
insmod /cfbcopyarea.ko 2>/dev/null || true
insmod /cfbimgblt.ko   2>/dev/null || true
insmod /disp.ko        2>/dev/null || echo "opendm init: insmod disp.ko failed"

# Stock-compatible ord_gpio_ctl (beeper /dev/ord_gpio_ctl ioctl interface).
if [ -f /ord_gpio_ctl.ko ]; then
    insmod /ord_gpio_ctl.ko 2>/dev/null && echo "opendm init: ord_gpio_ctl loaded" || echo "opendm init: insmod ord_gpio_ctl failed"
fi

# Stock-like analog_power (PE5/GPIO133) = output HIGH: base condition for
# HY3131/front-end bring-up and SPI probes on 6.12. Keep stable; no 595 changes.
if [ -x /bin/devmem ]; then
    devmem 0x01C20890 32 0x77177777 2>/dev/null || true
    devmem 0x01C208A0 32 0x00000020 2>/dev/null || true
    echo "opendm init: PE5 analog_power set HIGH"
fi

# HY3131 probe (passive SPI reads only) - log to serial for data capture.
echo "opendm init: hy3131 probe"
HY_SPIDEV=""
for _d in /dev/spidev0.0 /dev/spidev3.0; do
    [ -e "$_d" ] && HY_SPIDEV="$_d" && break
done
if [ -n "$HY_SPIDEV" ]; then
    echo "opendm init: $HY_SPIDEV present, reading HY3131"
    /opendm --hy3131-probe --spidev "$HY_SPIDEV" --len 16 --count 5 >/dev/ttyS0 2>&1 || echo "opendm init: hy3131 probe failed"
    /opendm --hy3131-probe --spidev "$HY_SPIDEV" --len 32 --count 3 >/dev/ttyS0 2>&1 || echo "opendm init: hy3131 probe (len32) failed"
    if [ -x /sbin/hy3131_tool ]; then
        echo "opendm init: hy3131_tool scan"
        /sbin/hy3131_tool "$HY_SPIDEV" scan 0x00 0x3f >/dev/ttyS0 2>&1 || echo "opendm init: hy3131_tool scan failed"
    fi
    if [ -x /sbin/hy3131_rd ]; then
        echo "opendm init: hy3131_rd readdata 0x00 len16"
        /sbin/hy3131_rd "$HY_SPIDEV" readdata 0x00 16 8 >/dev/ttyS0 2>&1 || echo "opendm init: hy3131_rd readdata failed"
        echo "opendm init: hy3131_rd acq len16"
        /sbin/hy3131_rd "$HY_SPIDEV" acq 16 8 >/dev/ttyS0 2>&1 || echo "opendm init: hy3131_rd acq failed"
    fi
else
    echo "opendm init: no spidev node for HY3131"
    ls -l /dev/spidev* >/dev/ttyS0 2>&1 || echo "opendm init: no /dev/spidev* nodes"
    # show SPI-related kernel messages for diagnostics
    dmesg | grep -i "spi\|spidev\|hy3131\|1c1f000\|1c69000" >/dev/ttyS0 2>&1 || true
fi

echo "opendm init: waiting for the display"
i=0
while [ $i -lt 50 ]; do
    [ -e /dev/fb0 ] && break
    usleep 100000 2>/dev/null || sleep 1
    i=$((i+1))
done

# Stop fbcon from repainting the console over the meter UI, then start UI ASAP.
if /sbin/kdgraphics; then
    echo "opendm init: console in graphics mode"
else
    echo "opendm init: kdgraphics failed"
fi

echo "opendm init: starting the meter UI on /dev/fb0"
# Run the meter with real hardware front end when available.
# HY3131 and 595 actuation enabled by default (validated on hardware). 10A/r6 and Ω 2WR r6 remain blocked in software.
# Override/extend via OPEN_DM_EXTRA_ARGS if needed.
HY_DEV=""
for _d in /dev/spidev0.0 /dev/spidev3.0; do
    [ -e "$_d" ] && HY_DEV="$_d" && break
done
OPEN_DM_EXTRA_ARGS="${OPEN_DM_EXTRA_ARGS:-}"
if [ -n "$HY_DEV" ]; then
    echo "opendm init: hardware $HY_DEV (actuate-hy3131, actuate-595)"
    /opendm --live --fb /dev/fb0 --device "$HY_DEV" --actuate-hy3131 --actuate-595 $OPEN_DM_EXTRA_ARGS </dev/null >/dev/ttyS0 2>&1 &
else
    echo "opendm init: no spidev, starting in simulated mode"
    /opendm --live --fb /dev/fb0 </dev/null >/dev/ttyS0 2>&1 &
fi

echo "opendm init: shell available on ttyS0"
"""
add_file_data("etc/init.d/rcS", rcs, 0o755)

# helper and app
add_file("sbin/kdgraphics", kdgraphics, 0o755)
add_file("opendm", meter, 0o755)

# optional strace for on-device ioctl tracing (CONT timing, etc.)
for _st in (os.path.join(os.path.dirname(out), "strace-arm"), "/tmp/strace-arm", "strace-arm", "strace"):
    if os.path.exists(_st):
        add_file("bin/strace", _st, 0o755)
        break

# optional HY3131 debug tools for manual SPI experiments on serial shell
for _ht in ("/tmp/opencode/hy3131_tool", os.path.join(os.path.dirname(meter), "..", "..", "..", "hy3131_tool"), "hy3131_tool"):
    if os.path.exists(_ht):
        add_file("sbin/hy3131_tool", _ht, 0o755)
        break
if os.path.exists("/tmp/opencode/hy3131_rd_arm"):
    add_file("sbin/hy3131_rd", "/tmp/opencode/hy3131_rd_arm", 0o755)
elif os.path.exists("/tmp/opencode/hy3131_rd"):
    add_file("sbin/hy3131_rd", "/tmp/opencode/hy3131_rd", 0o755)

# calibration data (stock cali_{func}_{range}.cal) for HY3131 decode
caldir = os.path.join(os.path.dirname(out), "caldata")
if os.path.isdir(caldir):
    add_dir("rigol")
    add_dir("rigol/data")
    for name in sorted(os.listdir(caldir)):
        p = os.path.join(caldir, name)
        if os.path.isfile(p):
            add_file("rigol/data/" + name, p, 0o644)

# kernel modules at /
for m in ("cfbfillrect.ko", "cfbcopyarea.ko", "cfbimgblt.ko", "disp.ko", "ord_gpio_ctl.ko"):
    p = os.path.join(moddir, m)
    if os.path.exists(p):
        add_file(m, p, 0o644)

def cpio_newc(entries):
    buf = bytearray()
    ino = 1
    for name, mode, data in entries + [("TRAILER!!!", 0, b"")]:
        if isinstance(data, str):
            payload = data.encode()
            filesize = len(payload)
        else:
            payload = data
            filesize = len(payload)
        n = name.encode() + b"\0"
        hdr = "070701" + "".join("%08x" % v for v in (
            ino, mode, 0, 0, 1, 0, filesize, 0, 0, 0, 0, len(n), 0
        ))
        buf += hdr.encode() + n
        buf += b"\0" * ((4 - (len(buf) % 4)) % 4)
        buf += payload
        buf += b"\0" * ((4 - (len(buf) % 4)) % 4)
        ino += 1
    return bytes(buf)

with open(out, 'wb') as f:
    f.write(gzip.compress(cpio_newc(entries), 9))

print(out, "entries:", len(entries))
PY

ls -lh "$out"
