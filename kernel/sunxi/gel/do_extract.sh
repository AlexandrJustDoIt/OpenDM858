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
# that word, so the word must appear in this file exactly once) and shows `sys.rigol.upstate`
# on its screen - the stock do_extract.sh reports progress there as pure numbers and reboots
# itself at the end, and so do we, so the end user sees the bar move and the meter restart.
#
# What this install does: puts the OpenDM858 boot image into the recovery slot (p10), the
# OpenDM858 falcon loader into the boot area of the user partition (sector 16, where the
# stock boot0 lives - the R40 BROM ignores eMMC boot partitions), and - unless told
# otherwise - makes it the default boot. Only these two are written and only these two are
# backed up to the stick first: the p6 magic (ANDROID!) and the p9 flag are well known and
# come back with the boot choice in the meter's System menu.
#
# Files next to the GEL on the USB stick that change what happens:
#   opendm858-stock-default.txt  keep the stock as the default boot (do not set the flag)
#   opendm858-no-flag.txt        install only: touch neither misc nor the p6 magic
#   opendm858-no-loader.txt      keep the stock loader (do not write sector 16)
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

# progress for the updater's screen: a pure number, like the stock install reports
pct() { setprop sys.rigol.upstate "$1" 2>/dev/null || true; echo "-- $1%"; }
err() { setprop sys.rigol.upstate "err:$1" 2>/dev/null || true; echo "err: $1"; exit "$2"; }

P6=/dev/block/mmcblk0p6
P9=/dev/block/mmcblk0p9
P10=/dev/block/mmcblk0p10
IMG=$SRC/tools/opendm858-boot.img
UBOOT=$SRC/tools/u-boot-sunxi-with-spl.bin

pct 5
[ -f "$IMG" ] || err "no image" 2
dd if="$IMG" bs=1 count=8 2>/dev/null | grep -q ANDROID! || err "not a boot image" 2
isz=$(wc -c < "$IMG")
psz=$(blockdev --getsize64 $P10 2>/dev/null || echo 0)
[ "$isz" -le "$psz" ] || err "image too big" 2

# backup: the things that cannot be restored by value + the stock /rigol/data folder
pct 20
if [ -n "$STICK" ] && [ ! -f "$STICK/opendm858-p10-stock-recovery.img" ]; then
	dd if=$P10 of="$STICK/opendm858-p10-stock-recovery.img" bs=1m 2>/dev/null
fi
if [ -n "$STICK" ] && [ -d /rigol/data ] && [ ! -d "$STICK/opendm858-rigol-data-backup" ]; then
	mkdir -p "$STICK/opendm858-rigol-data-backup" 2>/dev/null && cp -a /rigol/data/. "$STICK/opendm858-rigol-data-backup/" 2>/dev/null || true
fi
pct 35
# back up the stock loader (first 4 MiB of user area, contains boot0 at sector 16) BEFORE
# overwriting it, but only when sector 16 still holds the stock loader (eGON.BT0 v"4.0",
# not the falcon "SPL"). Keep it on the stick AND on the device so "Boot Default -> Stock"
# / loader restore can find it even without the stick.
if [ -f "$UBOOT" ] && [ ! -f "$STICK/opendm858-no-loader.txt" ]; then
	_loader_sig=$(dd if=/dev/block/mmcblk0 bs=1 skip=8196 count=8 2>/dev/null)
	_loader_ver=$(dd if=/dev/block/mmcblk0 bs=1 skip=8236 count=3 2>/dev/null)
	if [ "$_loader_sig" = "eGON.BT0" ] && [ "$_loader_ver" = "4.0" ]; then
		if [ -n "$STICK" ] && [ ! -f "$STICK/opendm858-stock-loader.img" ]; then
			dd if=/dev/block/mmcblk0 of="$STICK/opendm858-stock-loader.img" bs=1m count=4 2>/dev/null
		fi
		mkdir -p /data/opendm858 2>/dev/null
		if [ ! -f /data/opendm858/dm858-stock-loader-latest.img ]; then
			dd if=/dev/block/mmcblk0 of=/data/opendm858/dm858-stock-loader-latest.img bs=1m count=4 2>/dev/null
		fi
		# name also looked up by the on-device menu / restore docs
		if [ ! -f /data/opendm858/opendm858-stock-loader.img ] && [ -f /data/opendm858/dm858-stock-loader-latest.img ]; then
			cp /data/opendm858/dm858-stock-loader-latest.img /data/opendm858/opendm858-stock-loader.img 2>/dev/null || true
		fi
	fi
fi

pct 55
dd if="$IMG" of=$P10 bs=1m 2>/dev/null || err "write failed" 3
sync

pct 75
if [ ! -f "$STICK/opendm858-no-loader.txt" ] && [ -f "$UBOOT" ]; then
	[ "$(dd if="$UBOOT" bs=1 skip=4 count=8 2>/dev/null)" = "eGON.BT0" ] || err "not a sunxi loader" 2
	dd if="$UBOOT" of=/dev/block/mmcblk0 bs=1024 seek=8 2>&1 || err "loader write failed" 3
	sync
	# keep a copy for the System menu's boot choice (it swaps the loader both ways)
	mkdir -p /data/opendm858 2>/dev/null
	cp "$UBOOT" /data/opendm858/u-boot-sunxi-with-spl.bin 2>/dev/null || true
fi
# ensure the on-device stock-loader backup exists even on units that already had the falcon
# loader (so the sector-16 signature check above could not copy it). If a real stock-loader
# image is present on the stick (or we just made one), mirror it to /data/opendm858 for the menu.
if [ ! -f /data/opendm858/dm858-stock-loader-latest.img ]; then
	for _sl in "$STICK/opendm858-stock-loader.img" "$STICK/dm858-stock-loader.img" /data/media/sdcard/opendm858-stock-loader.img /data/media/sdcard/dm858-stock-loader-latest.img; do
		if [ -f "$_sl" ]; then
			_sig=$(dd if="$_sl" bs=1 skip=8196 count=8 2>/dev/null)
			_ver=$(dd if="$_sl" bs=1 skip=8236 count=3 2>/dev/null)
			if [ "$_sig" = "eGON.BT0" ] && [ "$_ver" = "4.0" ]; then
				mkdir -p /data/opendm858 2>/dev/null
				cp "$_sl" /data/opendm858/dm858-stock-loader-latest.img 2>/dev/null && break
			fi
		fi
	done
fi
if [ -f /data/opendm858/dm858-stock-loader-latest.img ] && [ ! -f /data/opendm858/opendm858-stock-loader.img ]; then
	cp /data/opendm858/dm858-stock-loader-latest.img /data/opendm858/opendm858-stock-loader.img 2>/dev/null || true
fi

pct 90
if [ ! -f "$STICK/opendm858-no-flag.txt" ] && [ ! -f "$STICK/opendm858-stock-default.txt" ]; then
	printf 'boot-recovery' | dd of=$P9 bs=512 seek=0 2>&1
	printf 'boot-recovery' | dd of=$P9 bs=512 seek=32 2>&1
	printf 'OPEN858!' | dd of=$P6 bs=512 seek=0 2>&1
	sync
fi

echo "done: $IMG -> $P10 ($isz bytes)"
# the stock's own install ends the same way: flag file, 100%, reboot
touch /mnt/tmp/upgrade.txt 2>/dev/null
pct 100
sync
sleep 1
reboot
