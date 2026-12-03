#!/system/bin/bash
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
#
# do_extract.sh: the OpenDM858 update hook of the stock Rigol updater.
#
# The stock flow (rigol/shell/do_update.sh): the update file <MODEL>Update.GEL is a gzip tar,
# unpacked to /mnt/tmp, and this script is run from there as root with the updater's second
# argument (1 = the user allowed replacing the current version). The updater checks
# the model line below against DM2058 before running us (its grep matches every line with
# that word, so the word must appear in this file exactly once) and shows `sys.rigol.upstate` on its
# screen, so we keep both contracts.
#
# What this install does: puts the OpenDM858 boot image into the recovery slot (p10) of the
# stock loader and - unless told otherwise - makes it the default boot. The stock boot (p6),
# the loader, the environment and the rigol partition (calibration, licence) are never written,
# except the eight magic bytes of p6 which the default-boot flag needs; disabling the flag in
# the meter's System menu (or restoring this package's stock-default file) brings them back.
#
# Files next to the GEL on the USB stick that change what happens:
#   opendm858-stock-default.txt  keep the stock as the default boot (do not set the flag)
#   opendm858-no-flag.txt        install only: touch neither misc nor the p6 magic
product_name=DM2058

SRC=/mnt/tmp
STICK=
for d in /mnt/media_rw/*; do
	for f in "$d"/*Update.GEL "$d"/*.GEL; do
		[ -f "$f" ] && STICK=$d && break
	done
	[ -n "$STICK" ] && break
done
LOG="${STICK:-/mnt/tmp}/opendm858-install.log"
exec >> "$LOG" 2>&1 || exit 4
echo "---- OpenDM858 install, $(date)"

say() { echo "$*"; setprop sys.rigol.upstate "$*" 2>/dev/null || true; }

P6=/dev/block/mmcblk0p6
P9=/dev/block/mmcblk0p9
P10=/dev/block/mmcblk0p10
IMG=$SRC/tools/opendm858-boot.img

[ -f "$IMG" ] || { say "err: no image"; exit 2; }
dd if="$IMG" bs=1 count=8 2>/dev/null | grep -q ANDROID! || { say "err: not a boot image"; exit 2; }
isz=$(wc -c < "$IMG")
psz=$(blockdev --getsize64 $P10 2>/dev/null || echo 0)
[ "$isz" -le "$psz" ] || { say "err: image too big"; exit 2; }

say "10 backing up the critical partitions"
if [ -n "$STICK" ]; then
	dd if=$P10 of="$STICK/opendm858-p10-stock-recovery.img" bs=1m 2>/dev/null
	# the small critical partitions: the stock boot (its magic is what the default-boot flag
	# breaks), the boot environment, misc (the flag's boot-recovery command), and the Android
	# identity (metadata, private, frp). boot0/boot1 are empty on this unit - not worth copying.
	say "15 backing up boot, env, misc and the identity"
	for p in p6:stock-boot p5:env p9:misc p12:metadata p13:private p14:frp; do
		part=${p%%:*}; what=${p#*:}
		dd if=/dev/block/mmcblk0${part} of="$STICK/opendm858-${part}-${what}.img" bs=1m 2>/dev/null
	done
fi

# the meter's own data - calibration, licence, productconfig - copied whole to the stick,
# timestamped so an earlier backup is never overwritten
say "20 backing up /rigol/data"
if [ -n "$STICK" ]; then
	stamp=$(date +%Y%m%d-%H%M%S 2>/dev/null || echo now)
	cp -a /rigol/data "$STICK/opendm858-rigol-data-$stamp" 2>/dev/null \
		|| say "warn: /rigol/data copy failed"
fi

say "40 writing OpenDM858 to the recovery slot"
dd if="$IMG" of=$P10 bs=1m 2>/dev/null || { say "err: write failed"; exit 3; }
sync

# our falcon U-Boot into the boot area of the user partition (sector 16, 8 KiB - where the
# stock boot0 lives; the R40 BROM ignores eMMC boot partitions). The stock loader is backed up
# to the stick first and comes back with `emmc-install.sh loader restore` or this package's
# stock loader file; opendm858-no-loader.txt keeps the stock loader entirely.
UBOOT=$SRC/tools/u-boot-sunxi-with-spl.bin
if [ ! -f "$STICK/opendm858-no-loader.txt" ] && [ -f "$UBOOT" ]; then
	[ "$(dd if="$UBOOT" bs=1 skip=4 count=8 2>/dev/null)" = "eGON.BT0" ] || { say "err: not a sunxi loader"; exit 2; }
	say "55 installing the OpenDM858 loader"
	if [ -n "$STICK" ] && [ ! -f "$STICK/opendm858-stock-loader.img" ]; then
		dd if=/dev/block/mmcblk0 of="$STICK/opendm858-stock-loader.img" bs=1m count=4 2>/dev/null
		say "57 stock loader backed up to the stick"
	fi
	dd if="$UBOOT" of=/dev/block/mmcblk0 bs=1k seek=8 conv=notrunc 2>/dev/null \
		|| { say "err: loader write failed"; exit 3; }
	sync
	# keep a copy for `default us` later (it reinstalls the loader from the system)
	cp "$UBOOT" /data/opendm858/u-boot-sunxi-with-spl.bin 2>/dev/null || true
fi

if [ ! -f "$STICK/opendm858-no-flag.txt" ] && [ ! -f "$STICK/opendm858-stock-default.txt" ]; then
	say "70 default boot: OpenDM858"
	printf 'boot-recovery' | dd of=$P9 bs=512 seek=0 conv=notrunc 2>/dev/null
	printf 'boot-recovery' | dd of=$P9 bs=512 seek=32 conv=notrunc 2>/dev/null
	printf 'OPEN858!' | dd of=$P6 bs=512 seek=0 conv=notrunc 2>/dev/null
	sync
fi

say "100 installed"
echo "done: $IMG -> $P10 ($isz bytes)"
exit 0
