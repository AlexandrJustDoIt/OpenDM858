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
# otherwise - makes it the default boot. The image puts its parts where its header says (U-Boot's
# standard addresses, src/kernel/sunxi/layout.env): the stock loader and our falcon loader
# read the header. What these two replace is backed up
# first: p10 to the stick; the stock loader (the first 4 MiB of the user area) into the meter
# (/data/opendm858, where System > Starts with in the settings finds it) and to the stick. Our loader
# goes in only if that copy of the stock one was kept: it boots the recovery slot whatever
# the flags say, so the stock comes back only with the stock loader. The p6 magic (ANDROID!)
# and the p9 flag, which make it the default, are well known and come back with Starts with: Stock.
#
# Files next to the GEL on the USB stick that change what happens:
#   opendm858-stock-default.txt  keep the stock as the default boot: no flag, and the stock
#                                loader stays (ours would boot OpenDM858 all the same)
#   opendm858-no-flag.txt        install only: touch neither misc nor the p6 magic
#   opendm858-no-loader.txt      keep the stock loader (do not write sector 16)
product_name=DM2058

# This runs on the stock's old toybox: it has dd, grep, wc, cp, mkdir, printf and the like, but
# not every option (no `head -c`, and dd's conv= is not used), so the script keeps to what the
# installs that shipped used. test-boot-choice.sh runs it against files: DM858_TEST is the folder
# that stands in for the meter; then the "devices" are plain files that dd must not truncate,
# and nothing reboots.
NOTRUNC=
if [ -n "${DM858_TEST:-}" ]; then
	SRC=$DM858_TEST/tmp; MEDIA=$DM858_TEST/media_rw; DISK=$DM858_TEST/mmcblk0
	KEEP=$DM858_TEST/data/opendm858; RIGOL=$DM858_TEST/rigol/data; NOTRUNC=conv=notrunc
else
	SRC=/mnt/tmp; MEDIA=/mnt/media_rw; DISK=/dev/block/mmcblk0
	KEEP=/data/opendm858; RIGOL=/rigol/data
fi
STICK=
for d in "$MEDIA"/*; do
	for f in "$d"/*Update.GEL "$d"/*.GEL; do
		[ -f "$f" ] && STICK=$d && break
	done
	[ -n "$STICK" ] && break
done
LOG="${STICK:-$SRC}/opendm858-install.log"
exec >> "$LOG" 2>&1 || exit 4
echo "---- OpenDM858 install, $(date)"

# progress for the updater's screen: a pure number, like the stock install reports
pct() { setprop sys.rigol.upstate "$1" 2>/dev/null || true; echo "-- $1%"; }
err() { setprop sys.rigol.upstate "err:$1" 2>/dev/null || true; echo "err: $1"; exit "$2"; }

P6=${DISK}p6
P9=${DISK}p9
P10=${DISK}p10
IMG=$SRC/tools/opendm858-boot.img
UBOOT=$SRC/tools/u-boot-sunxi-with-spl.bin

# The loader at sector 16 (8 KiB) of an image or the disk: ours is a mainline U-Boot SPL
# ("eGON.BT0" at 4, "SPL" at 0x14), the stock boot0 a sunxi loader without "SPL".
loader_kind() { # IMAGE OFFSET: ours, stock or none (dd | grep, as the boot image check)
	dd if="$1" bs=1 skip=$(($2 + 4)) count=8 2>/dev/null | grep -q eGON.BT0 || { echo none; return; }
	dd if="$1" bs=1 skip=$(($2 + 20)) count=3 2>/dev/null | grep -q SPL && echo ours || echo stock
}
# a stock loader backup: 4 MiB with the stock loader at sector 16
is_stock_backup() {
	[ -f "$1" ] && [ $(($(wc -c < "$1"))) -ge 4194304 ] && [ "$(loader_kind "$1" 8192)" = stock ]
}

pct 5
[ -f "$IMG" ] || err "no image" 2
dd if="$IMG" bs=1 count=8 2>/dev/null | grep -q ANDROID! || err "not a boot image" 2
isz=$(wc -c < "$IMG")
psz=$(blockdev --getsize64 $P10 2>/dev/null || wc -c < $P10)
[ $((isz)) -le $((psz)) ] || err "image too big" 2
# our loader: wanted unless the stick says otherwise, checked before anything is written
NOW=$(loader_kind $DISK 8192)
echo "loader at sector 16: $NOW"
[ ! -f "$UBOOT" ] || [ "$(loader_kind "$UBOOT" 0)" = ours ] || err "not the OpenDM858 loader" 2
LOADER=
if [ -f "$UBOOT" ] && [ ! -f "$STICK/opendm858-no-loader.txt" ] && [ ! -f "$STICK/opendm858-stock-default.txt" ]; then
	case "$NOW" in
	stock|ours) LOADER=1 ;;
	*) echo "no loader at sector 16 to replace: the loader stays" ;;
	esac
fi

# backup: the things that cannot be restored by value + the stock /rigol/data folder
pct 20
if [ -n "$STICK" ] && [ ! -f "$STICK/opendm858-p10-stock-recovery.img" ]; then
	dd if=$P10 of="$STICK/opendm858-p10-stock-recovery.img" bs=1048576 2>/dev/null
fi
if [ -n "$STICK" ] && [ -d "$RIGOL" ] && [ ! -d "$STICK/opendm858-rigol-data-backup" ]; then
	mkdir -p "$STICK/opendm858-rigol-data-backup" 2>/dev/null && cp -a "$RIGOL"/. "$STICK/opendm858-rigol-data-backup/" 2>/dev/null || true
fi
pct 35
# this meter's own stock loader, before ours replaces it: in the meter, then on the stick (the
# stock loader is still in place while they are written). A stick that holds a copy already -
# another meter's, or an earlier one - keeps it, and this one goes next to it.
if [ -n "$LOADER" ] && [ "$NOW" = stock ]; then
	KEPT=
	mkdir -p "$KEEP" 2>/dev/null
	if dd if=$DISK of="$KEEP/opendm858-stock-loader.img" bs=1048576 count=4 2>/dev/null \
		&& is_stock_backup "$KEEP/opendm858-stock-loader.img"; then
		KEPT="$KEEP/opendm858-stock-loader.img"
	fi
	if [ -n "$STICK" ]; then
		S="$STICK/opendm858-stock-loader.img"
		[ -f "$S" ] && S="$STICK/opendm858-stock-loader-$(date +%Y%m%d-%H%M%S).img"
		dd if=$DISK of="$S" bs=1048576 count=4 2>/dev/null
		[ -z "$KEPT" ] && is_stock_backup "$S" && KEPT="$S"
	fi
	if [ -n "$KEPT" ]; then
		echo "stock loader kept: $KEPT"
	else
		echo "no copy of the stock loader could be kept: the stock loader stays"
		LOADER=
	fi
fi

pct 55
dd if="$IMG" of=$P10 bs=1048576 $NOTRUNC 2>/dev/null || err "write failed" 3
sync

pct 75
if [ -n "$LOADER" ]; then
	dd if="$UBOOT" of=$DISK bs=1024 seek=8 $NOTRUNC 2>&1 || err "loader write failed" 3
	sync
fi
# a copy for System > Starts with in the settings, which puts it at sector 16 when it switches to
# OpenDM858 - the GEL's, also when the stock loader stays
if [ -f "$UBOOT" ]; then
	mkdir -p "$KEEP" 2>/dev/null
	cp "$UBOOT" "$KEEP/u-boot-sunxi-with-spl.bin" 2>/dev/null || true
fi

pct 90
if [ ! -f "$STICK/opendm858-no-flag.txt" ] && [ ! -f "$STICK/opendm858-stock-default.txt" ]; then
	printf 'boot-recovery' | dd of=$P9 bs=512 seek=0 $NOTRUNC 2>&1
	printf 'boot-recovery' | dd of=$P9 bs=512 seek=32 $NOTRUNC 2>&1
	printf 'OPEN858!' | dd of=$P6 bs=512 seek=0 $NOTRUNC 2>&1
	sync
fi

echo "done: $IMG -> $P10 ($isz bytes)"
# the stock's own install ends the same way: flag file, 100%, reboot
touch "$SRC/upgrade.txt" 2>/dev/null
pct 100
sync
sleep 1
[ -n "${DM858_TEST:-}" ] || reboot
