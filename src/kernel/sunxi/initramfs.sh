#!/bin/sh
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
# initramfs.sh: build the DM858's initramfs, the system the meter runs from RAM.
#
#   src/kernel/sunxi/initramfs.sh    writes src/kernel/sunxi/initramfs.cpio.zst
#
# Contents: busybox (shell, grep, coreutils, devmem, ...), opendm858, the kernel's modules (the display, the Wi-Fi
# sticks and the USB Ethernet adapters), the sticks' firmware, dropbear, wpa_supplicant with iw, chrony, and small
# helpers. /init is busybox init: rcS mounts /proc,/sys,/dev and the meter's partitions, loads the display
# modules (the console shows on the panel until the meter takes it), switches the console to graphics mode and starts
# the meter UI, then the network; a shell is respawned on ttyS0 for debugging.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
meter="$here/../../app/target/armv7-unknown-linux-musleabihf/release/opendm858"
modules="$here/out/base/modules.tar.gz"
busybox="$here/src/busybox-armv7l"
kdgraphics="$here/kdgraphics"
reboot_efex="$here/reboot-efex"
out="$here/initramfs.cpio.zst"

[ -f "$meter" ] || { echo "build the meter first: (cd src/app/meter && cargo build --release --target armv7-unknown-linux-musleabihf)" >&2; exit 1; }
[ -f "$busybox" ] || { echo "missing $busybox (ARM busybox binary)" >&2; exit 1; }
[ -f "$modules" ] || { echo "build the kernel first: src/kernel/sunxi/build.sh" >&2; exit 1; }

# The app must be this tree's. One left from another commit would go out under this version: About names the
# version and the build the app was made from, so a meter would show the old one and be offered the update it
# already has, again and again. A build of this commit with changes on top (-dirty) is fine for a test image;
# release.sh takes a clean one only. The About line is one string in the binary (src/app/meter/src/app/settings.rs).
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$here/../../app/meter/Cargo.toml" | head -1)
commit=$(git -C "$here" rev-parse --short HEAD 2>/dev/null || echo unknown)
if ! grep -a -q -F "OpenDM858 $version, build $commit" "$meter"; then
	echo "$meter is not this tree's app (OpenDM858 $version, build $commit): it says" \
		"\"$(grep -a -o -m1 'OpenDM858 [0-9][0-9A-Za-z.-]*, build [0-9a-f]*' "$meter" | head -1)\"" >&2
	echo "build it again: (cd src/app/meter && cargo build --release --target armv7-unknown-linux-musleabihf)" >&2
	[ "${OPEN_DM_ANY_APP:-}" = 1 ] || exit 1
	echo "OPEN_DM_ANY_APP=1: packing it anyway" >&2
fi

command -v arm-linux-gnueabihf-gcc >/dev/null 2>&1 || {
	echo "need arm-linux-gnueabihf-gcc (sudo src/kernel/sunxi/setup-host.sh)" >&2; exit 1; }
if [ ! -x "$kdgraphics" ] || [ "$here/kdgraphics.c" -nt "$kdgraphics" ]; then
	arm-linux-gnueabihf-gcc -static -O2 -s -o "$kdgraphics" "$here/kdgraphics.c"
fi
if [ ! -x "$reboot_efex" ] || [ "$here/reboot-efex.c" -nt "$reboot_efex" ]; then
	arm-linux-gnueabihf-gcc -static -O2 -s -o "$reboot_efex" "$here/reboot-efex.c"
fi

python3 - "$meter" "$busybox" "$kdgraphics" "$reboot_efex" "$modules" "$out" <<'PY'
import os, subprocess, sys, tarfile

meter, busybox, kdgraphics, reboot_efex, modules, out = sys.argv[1:]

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
    # reboot and poweroff are the wrappers in sbin/ (below): they go through the MCU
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

# inittab: run rcS once, then a login shell on serial; keep init respawning it
inittab = """\
::sysinit:/bin/sh /etc/init.d/rcS
ttyS0::respawn:/bin/sh
::ctrlaltdel:/sbin/reboot
::shutdown:/sbin/meter-power shutdown
"""
add_file_data("etc/inittab", inittab, 0o644)

# profile for a nicer interactive shell
profile = """\
export PATH=/bin:/sbin:/usr/bin:/usr/sbin
export PS1='dm858# '
"""
add_file_data("etc/profile", profile, 0o644)

# rcS: mount, load display, show boot log, hand off to opendm858, keep shell alive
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

# The CPU at one speed, its highest (1200 MHz): a change of speed writes the PMIC over I2C and relocks the CPU's PLL,
# every core on the 24 MHz oscillator meanwhile, and that holds the measurement's reads of the HY3131 up for
# milliseconds. cpufreq stays in the kernel, and its cooling device still slows the CPU at the 80 degree trip
# (docs/components/CPUFreq.md).
echo performance > /sys/devices/system/cpu/cpufreq/policy0/scaling_governor 2>/dev/null || true

# The meter's own partitions: the rigol one (p15) carries the calibration - unique per unit -
# and the data one (p8) keeps everything of ours in /data/opendm858: the calibration copy, the
# settings, the state. Nothing baked into the image is trusted for calibration: one unit's
# files would silently read another unit wrong.
mkdir -p /rigol /data
# The partitions show once the MMC driver has scanned the card, and with four cores up this script can get there
# first (on the meter they showed only 0.17 s before it): without p8 there are no settings, and the network falls
# back to DHCP. Wait for them, up to 10 s.
_w=0
while [ "$_w" -lt 100 ] && { [ ! -b /dev/mmcblk0p8 ] || [ ! -b /dev/mmcblk0p15 ]; }; do
    usleep 100000 2>/dev/null || { sleep 1; _w=$((_w + 9)); }
    _w=$((_w + 1))
done
[ "$_w" -eq 0 ] || echo "opendm858 init: waited $((_w / 10)).$((_w % 10)) s for the eMMC partitions"
if [ -b /dev/mmcblk0p8 ]; then
    mount -t ext4 /dev/mmcblk0p8 /data 2>/dev/null \
        && echo "opendm858 init: data partition (p8) mounted at /data" \
        || echo "opendm858 init: data partition (p8) mount failed"
fi
if [ -b /dev/mmcblk0p15 ]; then
    mount -t ext4 -o ro,noload /dev/mmcblk0p15 /rigol 2>/dev/null \
        && echo "opendm858 init: rigol partition (p15) mounted at /rigol" \
        || echo "opendm858 init: rigol partition (p15) mount failed"
    if [ -d /rigol/data ]; then
        # everything of ours lives in /data/opendm858: at the FIRST boot the unit's own
        # calibration is copied from /rigol/data into /data/opendm858/cal - the folder is on eMMC
        # and stays, so later boots use the copy and never touch the stock files
        if [ ! -s /data/opendm858/cal/cali_6_0.cal ] && [ -z "$(ls -A /data/opendm858/cal 2>/dev/null)" ]; then
            mkdir -p /data/opendm858/cal
            cp -a /rigol/data/. /data/opendm858/cal/ 2>/dev/null \
                && echo "opendm858 init: first boot - calibration moved to /data/opendm858/cal" \
                || echo "opendm858 init: calibration copy failed"
        else
            echo "opendm858 init: /data/opendm858/cal already holds this unit's calibration"
        fi
    fi
else
    echo "opendm858 init: no eMMC partition p15 - no calibration"
fi

# The display on mainline DRM: modprobe loads what each module needs with it, and the DRM device
# binds once the DSI host with its panel, the TCONs and the mixers are all there; its fbdev
# emulation (/dev/fb0) shows the console until the meter takes the panel.
echo "opendm858 init: loading display modules"
for m in phy-sun6i-mipi-dphy sun8i_tcon_top sun4i-tcon sun8i-mixer panel-rigol-jd9365 sun6i_mipi_dsi sun4i-drm; do
    modprobe "$m" 2>/dev/null || echo "opendm858 init: modprobe $m failed"
done

# USB WLAN sticks: rtl8xxxu (RTL8188EU) is in the kernel, the rtw88/rtw89 drivers cover the
# faster Realtek sticks (src/kernel/sunxi/modules/) and mt7921u the MediaTek MT7921AU ones (the kernel's
# own, built as a module). A stick plugged in later comes up through the kernel's uevent helper
# (/sbin/hotplug).
if [ -w /proc/sys/kernel/hotplug ]; then
    echo /sbin/hotplug > /proc/sys/kernel/hotplug
fi
echo "opendm858 init: loading WLAN modules"
for m in rtw88_8821au rtw89_8851bu mt7921u; do
    modprobe "$m" 2>/dev/null || echo "opendm858 init: modprobe $m failed"
done
# USB Ethernet adapters (the kernel's r8152, asix, ax88179_178a, dm9601, sr9700, cdc_ether and cdc_ncm, as
# modules): an adapter found before the helper above was set asked for its driver and nobody heard, so each
# device on the bus is asked again. modprobe knows the driver by the device's own words.
for a in /sys/bus/usb/devices/*/modalias; do
    [ -e "$a" ] && modprobe -q "$(cat "$a")" 2>/dev/null
done

if [ ! -e /dev/fb0 ]; then
    echo "opendm858 init: waiting for the display"
    i=0
    while [ $i -lt 50 ]; do
        [ -e /dev/fb0 ] && break
        usleep 100000 2>/dev/null || sleep 1
        i=$((i+1))
    done
fi

# The console in graphics mode: fbcon stops drawing (the meter shows its own buffers through KMS), then
# start the UI as soon as possible.
if /sbin/kdgraphics; then
    echo "opendm858 init: console in graphics mode"
else
    echo "opendm858 init: kdgraphics failed"
fi

# Prepare basic userspace files early
mkdir -p /etc/dropbear /root/.ssh /var/run /var/log
[ -f /etc/passwd ] || echo 'root::0:0:root:/root:/bin/sh' > /etc/passwd
[ -f /etc/group ] || echo 'root:x:0:' > /etc/group
[ -f /etc/shadow ] || echo 'root::19000:0:99999:7:::' > /etc/shadow
[ -f /etc/shells ] || echo '/bin/sh' > /etc/shells

# Minimal udhcpc script
if [ ! -x /etc/udhcpc.script ]; then
    cat > /etc/udhcpc.script <<'UDHCPC'
#!/bin/sh
# the NTP servers a lease names (option 42) go to chronyd, beside pool.ntp.org: a lab network may answer
# only its own
ntp_sources() {
  mkdir -p /run/chrony-dhcp
  rm -f /run/chrony-dhcp/"$interface".sources
  for s in $1; do echo "server $s iburst" >> /run/chrony-dhcp/"$interface".sources; done
  [ -x /usr/bin/chronyc ] && chronyc reload sources >/dev/null 2>&1
  true
}
case "$1" in
  deconfig) ip addr flush dev "$interface" 2>/dev/null || true; ntp_sources "" ;;
  bound|renew)
    ip addr flush dev "$interface" 2>/dev/null || true
    ip addr add "$ip/${mask:-24}" dev "$interface"
    if [ -n "$router" ]; then ip route del default 2>/dev/null || true; ip route add default via "$router" dev "$interface"; fi
    if [ -n "$dns" ]; then
      : > /etc/resolv.conf
      for ns in $dns; do echo "nameserver $ns" >> /etc/resolv.conf; done
    fi
    ntp_sources "$ntpsrv"
    ;;
esac
UDHCPC
    chmod 755 /etc/udhcpc.script
fi

# Start meter UI ASAP (after display is ready) so boot feels fast.
echo "opendm858 init: starting the meter UI on the panel"
# Run the meter with real hardware front end when available: it writes the HY3131 and switches the relays (the 595).
# Override/extend via OPEN_DM_EXTRA_ARGS if needed.
HY_DEV=/dev/spidev0.0
OPEN_DM_EXTRA_ARGS="${OPEN_DM_EXTRA_ARGS:-}"
# Remote command channel: `echo "key dci" > /tmp/opendm858-cmd` drives the live UI without a restart
# (debugging stays in live). The meter's output goes to the console and to /tmp/opendm858.log.
mkfifo /tmp/opendm858-cmd 2>/dev/null || true
if [ -e "$HY_DEV" ]; then
    echo "opendm858 init: hardware $HY_DEV (actuate-hy3131, actuate-595)"
    /opendm858 --live --display --device "$HY_DEV" --actuate-hy3131 --actuate-595 $OPEN_DM_EXTRA_ARGS </dev/null 2>&1 | tee /dev/ttyS0 /tmp/opendm858.log >/dev/null &
else
    echo "opendm858 init: no $HY_DEV, starting in simulated mode"
    /opendm858 --live --display </dev/null 2>&1 | tee /dev/ttyS0 /tmp/opendm858.log >/dev/null &
fi

# Network/SSH setup in background (do not block UI startup). Default: DHCP, SSH on; a static address starts as
# 192.168.50.147.
(
    # The wired interfaces: the meter's own socket, and a USB Ethernet adapter's when one is plugged in - its own
    # first. The wire is the one with a cable in (chosen below, once the meter's MAC is set); the meter follows
    # the cable from then on (src/app/meter/src/net.rs).
    on_usb() { case "$(readlink -f "/sys/class/net/$1/device" 2>/dev/null)" in */usb[0-9]*) return 0 ;; esac; return 1; }
    wired() {
        for _w in /sys/class/net/eth* /sys/class/net/en*; do [ -e "$_w" ] && ! on_usb "${_w##*/}" && echo "${_w##*/}"; done
        for _w in /sys/class/net/eth* /sys/class/net/en*; do [ -e "$_w" ] && on_usb "${_w##*/}" && echo "${_w##*/}"; done
    }
    NET_IF=""
    # Apply saved network config if present, else default DHCP
    STATE_FILE=""
    for _s in "$OPEN_DM_STATE_PATH" /data/opendm858/state.txt /var/lib/opendm858/state.txt /tmp/opendm858-state.txt; do
        [ -n "$_s" ] && [ -f "$_s" ] && STATE_FILE="$_s" && break
    done
    NET_MODE="dhcp"; NET_IP="192.168.50.147"; NET_MASK="255.255.255.0"; NET_GW="192.168.50.1"; NET_DNS="8.8.8.8"; SSH_ENABLED="1"
    WIFI_ON=""; WIFI_SSID=""; WIFI_PSK=""
    if [ -n "$STATE_FILE" ]; then
        NET_MODE=$(grep '^net_mode=' "$STATE_FILE" 2>/dev/null | tail -1 | cut -d= -f2-)
        NET_IP=$(grep '^net_ip=' "$STATE_FILE" 2>/dev/null | tail -1 | cut -d= -f2-)
        NET_MASK=$(grep '^net_mask=' "$STATE_FILE" 2>/dev/null | tail -1 | cut -d= -f2-)
        NET_GW=$(grep '^net_gw=' "$STATE_FILE" 2>/dev/null | tail -1 | cut -d= -f2-)
        NET_DNS=$(grep '^net_dns=' "$STATE_FILE" 2>/dev/null | tail -1 | cut -d= -f2-)
        SSH_ENABLED=$(grep '^ssh_enabled=' "$STATE_FILE" 2>/dev/null | tail -1 | cut -d= -f2-)
        WIFI_ON=$(grep '^wifi_on=' "$STATE_FILE" 2>/dev/null | tail -1 | cut -d= -f2-)
        WIFI_SSID=$(grep '^wifi_ssid=' "$STATE_FILE" 2>/dev/null | tail -1 | cut -d= -f2-)
        WIFI_PSK=$(grep '^wifi_psk=' "$STATE_FILE" 2>/dev/null | tail -1 | cut -d= -f2-)
        [ -n "$NET_MODE" ] || NET_MODE="dhcp"
        [ -n "$NET_IP" ] || NET_IP="192.168.50.147"
        [ -n "$NET_MASK" ] || NET_MASK="255.255.255.0"
        [ -n "$NET_GW" ] || NET_GW="192.168.50.1"
        [ -n "$NET_DNS" ] || NET_DNS="8.8.8.8"
        [ -n "$SSH_ENABLED" ] || SSH_ENABLED="1"
    fi
    # The meter's name is its model and serial number, from Rigol's productconfig.ini on p15 (MODEL = 8458: DM858,
    # 8459: DM858E; SN = ...): DM858-<serial>. Its wired MAC is the one the stock gives it (/system/bin/eth.sh), from
    # Rigol's mac.conf, so the router sees the same device under both systems; without the file the kernel's stays: a
    # random one on an installed meter, U-Boot's (made from the SoC's ID) on a FEL boot.
    HOST_NAME="DM858"; HOST_MAC=""
    if [ -f /rigol/data/productconfig.ini ]; then
        _code=$(grep -i '^ *MODEL *=' /rigol/data/productconfig.ini | head -1 | cut -d= -f2- | sed 's/^[^0-9]*\([0-9]*\).*/\1/')
        [ "$_code" != 8459 ] || HOST_NAME="DM858E"
        _sn=$(grep -i '^ *SN *=' /rigol/data/productconfig.ini | head -1 | cut -d= -f2- | tr -cd 'A-Za-z0-9-')
        [ -z "$_sn" ] || HOST_NAME=$(echo "$HOST_NAME-$_sn" | cut -c1-63)
    fi
    # a name given in Settings > Network (the app saves it as host_name=): letters, digits and hyphens, none at either
    # end - else the model and serial number above
    _hn=$([ -n "$STATE_FILE" ] && grep '^host_name=' "$STATE_FILE" 2>/dev/null | tail -1 | cut -d= -f2-)
    case "$_hn" in ''|-*|*-|*[!A-Za-z0-9-]*) ;; *) HOST_NAME=$(echo "$_hn" | cut -c1-63) ;; esac
    if [ -f /rigol/data/mac.conf ]; then
        _m=$(grep -i '^ *Mac Addr *=' /rigol/data/mac.conf | head -1 | cut -d= -f2- | tr -d ' :\r-' | tr 'A-F' 'a-f')
        # 12 hex digits, unicast (the first octet even), not all zero
        case "$_m" in
            000000000000) ;;
            [0-9a-f][02468ace][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f])
                HOST_MAC=$(echo "$_m" | sed 's/../&:/g; s/:$//') ;;
        esac
    fi
    hostname "$HOST_NAME"
    # Loopback up, and the links side by side - the wire and a WiFi dongle, in one subnet too: a route on a link
    # without carrier is ignored (an unplugged wire kept its subnet route first, and every reply went out of the
    # dead socket), and an interface answers ARP only for its own address, and asks with it. The kernel takes
    # "all" for every interface, a dongle plugged in later too.
    ip link set lo up 2>/dev/null || true
    for _c in all default; do
        echo 1 > /proc/sys/net/ipv4/conf/$_c/ignore_routes_with_linkdown 2>/dev/null || true
        echo 1 > /proc/sys/net/ipv4/conf/$_c/arp_ignore 2>/dev/null || true
        echo 2 > /proc/sys/net/ipv4/conf/$_c/arp_announce 2>/dev/null || true
    done
    # The meter's MAC goes to its own socket (an adapter keeps the one it came with), before the interface is up.
    # Then every wired interface is brought up, so that a cable shows, and the first with one is the wire - within
    # ten seconds: an adapter behind a hub is found five seconds into the boot, and its link takes three more. With
    # no cable anywhere it is the meter's own.
    OWN_IF=""
    for _n in $(wired); do on_usb "$_n" || { OWN_IF=$_n; break; }; done
    [ -z "$HOST_MAC" ] || [ -z "$OWN_IF" ] || ip link set "$OWN_IF" address "$HOST_MAC" 2>/dev/null || true
    for _i in 1 2 3 4 5 6 7 8 9 10; do
        for _n in $(wired); do
            ip link set "$_n" up 2>/dev/null || ifconfig "$_n" up 2>/dev/null || true
        done
        for _n in $(wired); do
            [ "$(cat "/sys/class/net/$_n/carrier" 2>/dev/null)" = 1 ] && NET_IF=$_n && break
        done
        [ -n "$NET_IF" ] && break
        sleep 1
    done
    [ -n "$NET_IF" ] || NET_IF=$(wired | head -1)
    if [ -n "$NET_IF" ]; then
        echo "opendm858 init: network iface $NET_IF mode=$NET_MODE ssh=$SSH_ENABLED name=$HOST_NAME mac=${HOST_MAC:-the kernel's}" >/dev/ttyS0 2>&1
        if [ "$NET_MODE" = "static" ] && [ -n "$NET_IP" ]; then
            # the dotted mask as a prefix length, octet by octet - any mask (255.255.252.0 is /22; the list of the
            # common ones made it /24); 24 when it gives none
            PREFIX=0
            for _o in $(echo "${NET_MASK:-255.255.255.0}" | tr . ' '); do
                case "$_o" in
                    255) PREFIX=$((PREFIX + 8)) ;; 254) PREFIX=$((PREFIX + 7)) ;; 252) PREFIX=$((PREFIX + 6)) ;;
                    248) PREFIX=$((PREFIX + 5)) ;; 240) PREFIX=$((PREFIX + 4)) ;; 224) PREFIX=$((PREFIX + 3)) ;;
                    192) PREFIX=$((PREFIX + 2)) ;; 128) PREFIX=$((PREFIX + 1)) ;;
                esac
            done
            [ "$PREFIX" -gt 0 ] || PREFIX=24
            ip addr flush dev "$NET_IF" 2>/dev/null || true
            ip addr add "$NET_IP/$PREFIX" dev "$NET_IF" 2>/dev/null || ifconfig "$NET_IF" "$NET_IP" netmask "${NET_MASK:-255.255.255.0}" 2>/dev/null || true
            if [ -n "$NET_GW" ]; then ip route add default via "$NET_GW" dev "$NET_IF" 2>/dev/null || route add default gw "$NET_GW" "$NET_IF" 2>/dev/null || true; fi
            if [ -n "$NET_DNS" ]; then : > /etc/resolv.conf; for ns in $NET_DNS; do echo "nameserver $ns" >> /etc/resolv.conf; done; fi
        else
            udhcpc -i "$NET_IF" -x hostname:"$HOST_NAME" -O ntpsrv -s /etc/udhcpc.script -p /var/run/udhcpc.$NET_IF.pid -b >/dev/ttyS0 2>&1 || true
        fi
    else
        echo "opendm858 init: no ethernet interface found" >/dev/ttyS0 2>&1
    fi
    # the wire is set up: from here the meter follows the cable itself (it waits for this file,
    # src/app/meter/src/net.rs)
    : > /var/run/opendm858-wire
    # WiFi (a USB dongle): rejoin the last network on boot - what APPLY in Settings > Network saved.
    # The dongle needs a moment to probe after USB, so wait up to 5 s for its interface.
    if [ "$WIFI_ON" = "1" ] && [ -n "$WIFI_SSID" ]; then
        WLAN=""
        for _i in 1 2 3 4 5; do
            for _n in /sys/class/net/wl*; do
                [ -e "$_n" ] && WLAN=$(basename "$_n") && break
            done
            [ -n "$WLAN" ] && break
            sleep 1
        done
        if [ -n "$WLAN" ]; then
            echo "opendm858 init: wifi $WLAN -> $WIFI_SSID" >/dev/ttyS0 2>&1
            {
                echo "ctrl_interface=/var/run/wpa_supplicant"
                echo "update_config=1"
                echo "network={"
                printf '\tssid="%s"\n' "$WIFI_SSID"
                if [ -n "$WIFI_PSK" ]; then
                    printf '\tpsk="%s"\n' "$WIFI_PSK"
                    printf '\tkey_mgmt=WPA-PSK\n'
                else
                    printf '\tkey_mgmt=NONE\n'
                fi
                echo "}"
            } > /etc/wpa_supplicant.conf
            wpa_supplicant -B -i "$WLAN" -c /etc/wpa_supplicant.conf >/dev/ttyS0 2>&1 || true
            udhcpc -i "$WLAN" -x hostname:"$HOST_NAME" -O ntpsrv -s /etc/udhcpc.script -p /var/run/udhcpc.$WLAN.pid -b >/dev/ttyS0 2>&1 || true
        else
            echo "opendm858 init: wifi dongle not found (wifi_on=1)" >/dev/ttyS0 2>&1
        fi
    fi
    if [ "$SSH_ENABLED" != "0" ] && [ -x /usr/sbin/dropbear ]; then
        # The host key is generated once and kept on the eMMC: keygen waits for the kernel
        # RNG and costs a second or two of every boot.
        if [ -f /data/opendm858/dropbear_ed25519_host_key ]; then
            cp /data/opendm858/dropbear_ed25519_host_key /etc/dropbear/
        fi
        if [ ! -f /etc/dropbear/dropbear_ed25519_host_key ]; then
            /usr/bin/dropbearkey -t ed25519 -f /etc/dropbear/dropbear_ed25519_host_key >/dev/ttyS0 2>&1 || true
            cp /etc/dropbear/dropbear_ed25519_host_key /data/opendm858/ 2>/dev/null || true
        fi
        # Skip RSA key generation by default: slow on Cortex-A7 and not required for modern clients.
        /usr/sbin/dropbear -R -B -p 22 >/dev/ttyS0 2>&1 || echo "opendm858 init: dropbear failed" >/dev/ttyS0 2>&1
        echo "opendm858 init: dropbear SSH started (port 22)" >/dev/ttyS0 2>&1
    elif [ "$SSH_ENABLED" != "0" ]; then
        echo "opendm858 init: dropbear not installed" >/dev/ttyS0 2>&1
    fi
    # The clock (docs/components/RTC.md): chronyd sets it from NTP - pool.ntp.org and the servers a lease
    # names - steps a clock that booted far off in its first three updates and slews it after, and keeps the
    # RX8010 (rtc0) with it: the kernel writes the RTC every 11 minutes while chronyd keeps the time synced
    # (rtcsync). Its drift file, the clock's learnt rate, lives on /data where /data takes writes (an
    # installed meter), in RAM otherwise (a test boot mounts /data read-only). It serves no one: no NTP port,
    # no remote chronyc, only the local socket the app asks.
    if [ -x /usr/sbin/chronyd ]; then
        mkdir -p /run/chrony /run/chrony-dhcp /var/lib/chrony
        # chronyd opens its command socket (chronyc's way in) only in a directory others cannot enter
        chmod 0770 /run/chrony
        DRIFT=/var/lib/chrony/drift
        if [ -d /data/opendm858 ] && touch /data/opendm858/.chrony-test 2>/dev/null; then
            rm -f /data/opendm858/.chrony-test
            DRIFT=/data/opendm858/chrony.drift
        fi
        cat > /etc/chrony.conf <<CHRONY
pool pool.ntp.org iburst maxsources 4
sourcedir /run/chrony-dhcp
makestep 1 3
rtcsync
driftfile $DRIFT
port 0
cmdport 0
CHRONY
        if /usr/sbin/chronyd -f /etc/chrony.conf >/dev/ttyS0 2>&1; then
            echo "opendm858 init: chronyd started (drift file $DRIFT)" >/dev/ttyS0 2>&1
        else
            echo "opendm858 init: chronyd failed" >/dev/ttyS0 2>&1
        fi
    fi
) &

echo "opendm858 init: shell available on ttyS0"
"""
add_file_data("etc/init.d/rcS", rcs, 0o755)

# helper and app
add_file("sbin/kdgraphics", kdgraphics, 0o755)
add_file("sbin/reboot-efex", reboot_efex, 0o755)
# The kernel's uevent helper: load the module a hot-plugged device asks for - the WLAN sticks
# plugged in after boot come this way. devtmpfs makes the device nodes by itself.
add_file_data("sbin/hotplug", """#!/bin/sh
if [ -n "$MODALIAS" ]; then
    modprobe -q "$MODALIAS" 2>/dev/null
fi
exit 0
""", 0o755)
# reboot and poweroff: the MCU restarts or switches off the whole meter, the panel included, at
# the end of the shutdown (meter-power.sh); reboot efex resets the SoC alone, as FEL needs
add_file("sbin/meter-power", os.path.join(os.path.dirname(reboot_efex), "meter-power.sh"), 0o755)
add_file_data("sbin/reboot", """#!/bin/sh
case "$1" in
  efex|fel)
    shift
    exec /sbin/reboot-efex "${1:-efex}"
    ;;
esac
/sbin/meter-power intent restart
exec /bin/busybox reboot "$@"
""", 0o755)
add_file_data("sbin/poweroff", """#!/bin/sh
/sbin/meter-power intent off
exec /bin/busybox poweroff "$@"
""", 0o755)
add_link("bin/reboot", "../sbin/reboot")
add_link("bin/poweroff", "../sbin/poweroff")
add_file("opendm858", meter, 0o755)

# dropbear SSH server/client keygen (optional, for Ethernet shell access)
_dropbear = os.path.join(os.path.dirname(out), "dropbear-arm")
_dropbearkey = os.path.join(os.path.dirname(out), "dropbearkey-arm")
if os.path.exists(_dropbear):
    add_dir("usr/sbin")
    add_file("usr/sbin/dropbear", _dropbear, 0o755)
if os.path.exists(_dropbearkey):
    add_dir("usr/bin")
    add_file("usr/bin/dropbearkey", _dropbearkey, 0o755)

# wpa_supplicant for the WiFi dongle (optional, built by build-wpa-supplicant.sh)
_wpa = os.path.join(os.path.dirname(out), "wpa_supplicant-arm")
if os.path.exists(_wpa):
    add_dir("usr/sbin")
    add_file("usr/sbin/wpa_supplicant", _wpa, 0o755)
# iw, the scanner behind the SSID list (optional, same build)
_iw = os.path.join(os.path.dirname(out), "iw-arm")
if os.path.exists(_iw):
    add_dir("usr/sbin")
    add_file("usr/sbin/iw", _iw, 0o755)

# chrony (optional, built by build-chrony.sh): chronyd keeps the clock on NTP time and the RTC with it,
# chronyc asks it how the clock stands (the app's Hardware page)
_chronyd = os.path.join(os.path.dirname(out), "chronyd-arm")
_chronyc = os.path.join(os.path.dirname(out), "chronyc-arm")
if os.path.exists(_chronyd):
    add_dir("usr/sbin")
    add_file("usr/sbin/chronyd", _chronyd, 0o755)
if os.path.exists(_chronyc):
    add_dir("usr/bin")
    add_file("usr/bin/chronyc", _chronyc, 0o755)

# the dongles' firmware (optional): src/kernel/sunxi/firmware/... -> /lib/firmware/...
# the directory entries matter: the kernel's initramfs unpacker does not create
# parents for file entries (the files silently vanish without them)
_fw = os.path.join(os.path.dirname(out), "firmware")
if os.path.isdir(_fw):
    add_dir("lib")
    add_dir("lib/firmware")
    for _root, _dirs, _files in os.walk(_fw):
        for _d in sorted(_dirs):
            add_dir("lib/firmware/" + os.path.relpath(os.path.join(_root, _d), _fw).replace(os.sep, "/"))
        for _name in sorted(_files):
            _src = os.path.join(_root, _name)
            add_file("lib/firmware/" + os.path.relpath(_src, _fw).replace(os.sep, "/"), _src, 0o644)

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
            add_file_data(name, t.extractfile(m).read(), 0o644)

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

# zstd -19: smaller than gzip -9, and the kernel unpacks it faster (CONFIG_RD_ZSTD)
subprocess.run(["zstd", "-19", "-q", "-f", "-o", out], input=cpio_newc(entries), check=True)
print(out, "entries:", len(entries))
PY

ls -lh "$out"
