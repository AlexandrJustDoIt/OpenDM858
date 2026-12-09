#!/bin/sh
# restore-stock.sh - restore the stock Rigol DM858 boot loader so the meter boots stock firmware.
#
# Use this when OpenDM858 was installed but "Boot Default -> Stock" does not bring the stock
# firmware back (the falcon loader keeps booting p10). It writes the original stock loader
# back to the eMMC user area (first 4 MiB, sector 16) and clears the recovery boot flag.
#
# This does NOT touch the stock system, calibration (/rigol/data, p15), or the OpenDM858
# image in p10 (you can still boot OpenDM858 later with "adb reboot recovery").
#
# Runs on your PC. Needs ssh (OpenDM858, recommended) or adb (stock/Android) access.
# DRY RUN by default - nothing is written until you pass --yes.
#
# Usage:
#   ./restore-stock.sh --ssh root@<IP> [--key ~/.ssh/id_ed25519_dm858] [--yes]
#   ./restore-stock.sh --adb [--serial <id>] [--yes]
#   ./restore-stock.sh --ssh root@192.168.50.147 --yes
#
# The stock loader image (dm858-stock-loader.img, 4 MiB, same for all DM858) must be in the
# same directory as this script, or pass --image /path/to/dm858-stock-loader.img.

set -e

DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
IMG="$DIR/dm858-stock-loader.img"
MODE=""
TARGET=""
KEY=""
SERIAL=""
YES=""

die() { echo "error: $*" >&2; exit 1; }
say() { echo "== $*"; }

while [ $# -gt 0 ]; do
	case "$1" in
		--ssh)    MODE=ssh; TARGET="${2:-}"; shift 2 ;;
		--adb)    MODE=adb; shift ;;
		--serial) SERIAL="${2:-}"; shift 2 ;;
		--key)    KEY="${2:-}"; shift 2 ;;
		--image)  IMG="${2:-}"; shift 2 ;;
		--yes)    YES=1; shift ;;
		-h|--help) sed -n '2,30p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
		*) die "unknown argument: $1 (see --help)" ;;
	esac
done

[ -n "$MODE" ] || die "choose a transport: --ssh root@<IP>  or  --adb  (see --help)"
[ "$MODE" = ssh ] && [ -z "$TARGET" ] && die "--ssh needs a target, e.g. --ssh root@192.168.50.147"
[ -f "$IMG" ] || die "stock loader image not found: $IMG"

# verify the image (size + eGON magic + version marker)
SIZE=$(wc -c < "$IMG" | tr -d ' ')
[ "$SIZE" = "4194304" ] || die "bad image size: $SIZE bytes (expected 4194304)"

MAGIC=$(dd if="$IMG" bs=1 skip=8196 count=8 2>/dev/null)
[ "$MAGIC" = "eGON.BT0" ] || die "bad image: eGON.BT0 magic not found at sector 16 (is this the stock loader?)"

VER=$(dd if="$IMG" bs=1 skip=8236 count=3 2>/dev/null)
[ "$VER" = "4.0" ] || die "bad image: stock boot0 version '4.0' not found (is this the stock loader?)"

say "image OK: $IMG (4 MiB, stock eGON.BT0 boot0 v4.0)"

rsh() {
	if [ "$MODE" = ssh ]; then
		# shellcheck disable=SC2086
		ssh $SSH_OPTS "$TARGET" "$@"
	else
		if [ -n "$SERIAL" ]; then adb -s "$SERIAL" shell "$@"; else adb shell "$@"; fi
	fi
}

rcp() {
	# rcp local remote
	if [ "$MODE" = ssh ]; then
		# shellcheck disable=SC2086
		scp $SSH_OPTS "$1" "$TARGET:$2"
	else
		if [ -n "$SERIAL" ]; then adb -s "$SERIAL" push "$1" "$2"; else adb push "$1" "$2"; fi
	fi
}

SSH_OPTS="-o StrictHostKeyChecking=accept-new -o ConnectTimeout=10"
if [ -n "$KEY" ]; then
	SSH_OPTS="$SSH_OPTS -i $KEY -o IdentitiesOnly=yes"
fi
# The stock/OpenDM858 dropbear often needs these on modern OpenSSH clients:
SSH_OPTS="$SSH_OPTS -o HostKeyAlgorithms=+ssh-rsa -o PubkeyAcceptedAlgorithms=+ssh-rsa"

say "checking connection ($MODE ${TARGET}${SERIAL}) ..."
rsh "echo ok" >/dev/null 2>&1 || die "cannot reach the device over $MODE (check IP/adb, and that OpenDM858/stock is running)"

# detect device paths (OpenDM858 uses /dev/mmcblk0, stock Android uses /dev/block/mmcblk0)
DEV=$(rsh "if [ -b /dev/mmcblk0 ]; then echo /dev/mmcblk0; elif [ -b /dev/block/mmcblk0 ]; then echo /dev/block/mmcblk0; fi" 2>/dev/null | tr -d '\r')
[ -n "$DEV" ] || die "cannot find mmcblk0 on the device"
P6="${DEV}p6"
P9="${DEV}p9"
[ "$DEV" = "/dev/block/mmcblk0" ] && P6="/dev/block/mmcblk0p6" && P9="/dev/block/mmcblk0p9"

say "device: $DEV  (p6=$P6  p9=$P9)"

say "current state (read-only):"
rsh "echo -n '  loader@8192: '; dd if=$DEV bs=1 skip=8192 count=16 2>/dev/null | od -An -tx1 | tr -s ' \n' ' '; echo" 2>/dev/null || true
rsh "echo -n '  p6 magic:    '; dd if=$P6 bs=1 count=8 2>/dev/null; echo" 2>/dev/null || true
rsh "echo -n '  p9 head:     '; dd if=$P9 bs=1 count=16 2>/dev/null | od -An -tx1 | tr -s ' \n' ' '; echo" 2>/dev/null || true

echo
echo "This will:"
echo "  1) write the STOCK loader (4 MiB) to $DEV  (sector 0-8191, includes sector 16 boot0)"
echo "  2) restore p6 boot magic to ANDROID!  (so the stock loader boots the stock system)"
echo "  3) clear the boot-recovery flag in p9 (misc)"
echo "  4) sync"
echo
echo "It will NOT touch: stock system, calibration (/rigol/data, p15), or the OpenDM858 image in p10."
echo "Afterwards: COLD power cycle the meter (power off, wait 10 s, power on) - not a warm reboot."
echo

if [ -z "$YES" ]; then
	say "DRY RUN - no changes made. Re-run with --yes to apply."
	exit 0
fi

say "copying loader image to the device ..."
RIMG="/tmp/dm858-stock-loader.img"
rcp "$IMG" "$RIMG"

say "verifying copy on device ..."
RSZ=$(rsh "wc -c < $RIMG" 2>/dev/null | tr -d '\r ')
[ "$RSZ" = "4194304" ] || die "copy size mismatch on device: $RSZ"

say "writing stock loader to $DEV (first 4 MiB) ..."
rsh "dd if=$RIMG of=$DEV bs=1048576 count=4 conv=notrunc && sync"

say "restoring p6 magic to ANDROID! ..."
rsh "printf 'ANDROID!' | dd of=$P6 bs=1 seek=0 count=8 conv=notrunc"

say "clearing misc (p9) boot-recovery flag ..."
rsh "dd if=/dev/zero of=$P9 bs=512 seek=0  count=1 conv=notrunc; dd if=/dev/zero of=$P9 bs=512 seek=32 count=1 conv=notrunc; sync"

say "verifying ..."
rsh "echo -n '  loader@8192: '; dd if=$DEV bs=1 skip=8192 count=16 2>/dev/null | od -An -tx1 | tr -s ' \n' ' '; echo" 2>/dev/null || true
rsh "echo -n '  p6 magic:    '; dd if=$P6 bs=1 count=8 2>/dev/null; echo" 2>/dev/null || true

say "done. Now COLD power cycle the meter (power off, wait ~10 s, power on)."
say "It should boot the stock Rigol firmware. OpenDM858 remains in p10 (adb reboot recovery)."
