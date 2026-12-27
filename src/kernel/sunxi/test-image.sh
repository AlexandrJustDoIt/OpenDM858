#!/bin/sh
# Copyright (C) 2026 OpenDM858
# SPDX-License-Identifier: GPL-2.0-or-later
# test-image.sh: a copy of an initramfs that is safe to try on a meter: it cannot write the eMMC. With GUARD_NET=1
# the meter also reboots into FEL when the host stops answering, so a change that breaks the network still leaves a
# way back in.
#
#   src/kernel/sunxi/test-image.sh [ARCHIVE]                 ARCHIVE: .cpio.zst or .cpio.gz, default initramfs.cpio.zst
#   GUARD_NET=1 src/kernel/sunxi/test-image.sh [ARCHIVE]     the same with the FEL guard
#   INITRAMFS=src/kernel/sunxi/out/test/initramfs.cpio.zst src/kernel/sunxi/fel-boot.sh
#
# The copy is the archive unchanged except for its init script (etc/init.d/rcS), which first runs /sbin/test-guard:
# - It sets every eMMC read-only (`blockdev --setro` on the whole disk, which covers its partitions), before
#   anything mounts it: no write reaches the eMMC, whatever the image under test does. The data partition (p8) is
#   mounted ro,noload, so /data still reads but nothing writes it, and an unclean journal is not replayed. A disk
#   that cannot be set read-only sends the meter to FEL at once; one that appears late is caught within a second.
# - With GUARD_NET=1 it starts the FEL guard: a ping to GUARD_HOST every second, and /sbin/reboot-efex when no answer
#   came in the first GUARD_FIRST seconds after the kernel started, or none for GUARD_QUIET seconds after one. In FEL
#   the meter waits for fel-boot.sh; a power cycle boots what the eMMC holds. It takes the stock loader in the eMMC,
#   whose boot0 enters FEL on the flag reboot-efex leaves; with OpenDM858's the meter starts from the eMMC instead.
#   The guard is for the test it covers: a meter left running on it goes dark at the first short gap in the network
#   (this machine asleep, a link renewed), so a meter that stays on is booted without it.
# On the meter, `touch /tmp/guard-off` pauses the guard (a test that takes the network down on purpose), and
# removing the file arms it again, counting from then. /etc/motd says it is a test image, so ssh logins see it.
#
# Settings (environment):
#   GUARD_NET    1: the FEL guard; default 0, none (the eMMC read-only alone)
#   GUARD_HOST   the IPv4 address to ping: default this machine's address on its default route
#   GUARD_FIRST  seconds to wait for the first answer: default 120 (the boot, the link and DHCP)
#   GUARD_QUIET  seconds without an answer after that: default 20
#   OUT          the test archive: default src/kernel/sunxi/out/test/initramfs.cpio.zst
set -eu
here=$(cd "$(dirname "$0")" && pwd)
in=${1:-$here/initramfs.cpio.zst}
out=${OUT:-$here/out/test/initramfs.cpio.zst}
net=${GUARD_NET:-0}
first=${GUARD_FIRST:-120}
quiet=${GUARD_QUIET:-20}
host=""

[ -f "$in" ] || { echo "missing $in (run initramfs.sh)" >&2; exit 1; }
case $net in 0 | 1) ;; *) echo "GUARD_NET is 0 or 1: $net" >&2; exit 1 ;; esac
if [ "$net" = 1 ]; then
	host=${GUARD_HOST:-$(ip -4 -o route get 192.0.2.1 2>/dev/null | sed -n 's/.* src \([0-9.]*\).*/\1/p')}
	[ -n "$host" ] || { echo "no address of this machine found: set GUARD_HOST" >&2; exit 1; }
	case $host in *[!0-9.]* | .* | *.) echo "GUARD_HOST is an IPv4 address: $host" >&2; exit 1 ;; esac
	case "$first,$quiet" in *[!0-9,]* | ,* | *,) echo "GUARD_FIRST and GUARD_QUIET are whole seconds" >&2; exit 1 ;; esac
	what="the eMMC read-only, and FEL when $host stops answering"
else
	what="the eMMC read-only (no FEL guard: GUARD_NET=1 adds it)"
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
root=$work/root
mkdir "$root"
case $in in
*.zst) zstd -dc "$in" ;;
*.gz) gzip -dc "$in" ;;
*) cat "$in" ;;
esac | (cd "$root" && cpio -id --quiet)

rcs=$root/etc/init.d/rcS
[ -f "$rcs" ] || { echo "$in has no etc/init.d/rcS" >&2; exit 1; }
[ ! -e "$root/sbin/test-guard" ] || { echo "$in is a test image already" >&2; exit 1; }
for f in sbin/reboot-efex bin/busybox; do
	[ -x "$root/$f" ] || { echo "$in has no $f" >&2; exit 1; }
done

# /data read-only: on a read-only disk a read-write mount fails, and a read-only one would replay the journal
sed -i 's|^\( *mount -t ext4\) \(/dev/mmcblk0p8 /data\)|\1 -o ro,noload \2|' "$rcs"
grep -q 'mount -t ext4 -o ro,noload /dev/mmcblk0p8 /data' "$rcs" || { echo "the data partition's mount was not found" >&2; exit 1; }
if grep -n 'mount.*mmcblk' "$rcs" | grep -v 'ro,noload'; then
	echo "an eMMC mount above is not read-only: teach this script about it" >&2
	exit 1
fi

# the guard runs right after /proc, /sys and /dev are mounted, before anything touches the eMMC
grep -q '^mount -t debugfs ' "$rcs" || { echo "the line to start the guard after was not found" >&2; exit 1; }
sed -i '/^mount -t debugfs /a\
\
# TEST IMAGE (src/kernel/sunxi/test-image.sh): the eMMC read-only first of all (/sbin/test-guard says the rest)\
/sbin/test-guard' "$rcs"

cat > "$root/sbin/test-guard" <<EOF
#!/bin/sh
# The test image's guard (src/kernel/sunxi/test-image.sh): $what.
NET=$net HOST=$host FIRST=$first QUIET=$quiet
EOF
cat >> "$root/sbin/test-guard" <<'EOF'
say() {
	echo "test image: $*" > /dev/ttyS0
	echo "test image: $*" > /dev/tty0
} 2>/dev/null
fel() {
	say "$* - rebooting into FEL"
	sync
	while :; do
		/sbin/reboot-efex
		sleep 5
	done
}
# Every MMC disk read-only. A partition is read-only when its disk is, so the disks are set and every
# block device is checked.
readonly_all() {
	for d in /dev/mmcblk*; do
		[ -b "$d" ] || continue
		[ "$(busybox blockdev --getro "$d" 2>/dev/null)" = 1 ] && continue
		busybox blockdev --setro "$d" 2>/dev/null
		[ "$(busybox blockdev --getro "$d" 2>/dev/null)" = 1 ] || fel "$d could not be set read-only"
	done
}

# the eMMC may still be probing: wait up to 10 s for it (the loop below catches a later one)
i=0
while [ ! -b /dev/mmcblk0 ] && [ $i -lt 10 ]; do
	sleep 1
	i=$((i + 1))
done
readonly_all
if [ -b /dev/mmcblk0 ]; then
	say "the eMMC is read-only"
else
	say "no eMMC yet"
fi
if [ "$NET" = 1 ]; then
	say "FEL unless $HOST answers in the first ${FIRST}s, and then whenever it is silent for ${QUIET}s (touch /tmp/guard-off pauses)"
else
	say "no FEL guard"
fi

(
	last=""
	while :; do
		now=$(cut -d. -f1 /proc/uptime)
		readonly_all
		if [ "$NET" != 1 ]; then
			:
		elif [ -e /tmp/guard-off ]; then
			last=$now
		elif ping -c 1 -W 1 "$HOST" >/dev/null 2>&1; then
			[ -n "$last" ] || say "$HOST answers: FEL after ${QUIET}s of silence"
			last=$now
		elif [ -z "$last" ]; then
			[ "$now" -lt "$FIRST" ] || fel "no answer from $HOST in the first ${FIRST}s"
		else
			[ $((now - last)) -lt "$QUIET" ] || fel "no answer from $HOST for ${QUIET}s"
		fi
		sleep 1
	done
) </dev/null >/dev/null 2>&1 &
EOF
chmod 755 "$root/sbin/test-guard"

if [ "$net" = 1 ]; then
	cat >> "$root/etc/motd" <<EOF
TEST IMAGE (src/kernel/sunxi/test-image.sh): the eMMC is read-only, and the meter reboots into FEL when $host gives
no answer for ${quiet}s (or none in the first ${first}s of the boot). touch /tmp/guard-off pauses that.
EOF
else
	cat >> "$root/etc/motd" <<EOF
TEST IMAGE (src/kernel/sunxi/test-image.sh): the eMMC is read-only. No FEL guard.
EOF
fi

mkdir -p "$(dirname "$out")"
(cd "$root" && find . | LC_ALL=C sort | cpio -o -H newc -R 0:0 --quiet) | zstd -19 -q -f -o "$out"
if [ "$net" = 1 ]; then
	echo "$out: $(basename "$in") with the eMMC read-only, and FEL when $host is silent (${first}s first, then ${quiet}s)"
else
	echo "$out: $(basename "$in") with $what"
fi
echo "boot it: INITRAMFS=$out $here/fel-boot.sh"
