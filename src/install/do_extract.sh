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
# OpenDM858 falcon loader into the boot area of the eMMC (sector 16, where the stock boot0
# lives), and - unless told otherwise - makes it the default boot. The writing is
# emmc-install.sh's, which comes in the update file beside the image: a power cut leaves the
# stock or OpenDM858 to start, wherever it comes. What these two replace is backed up first: p10
# to the stick; the stock loader (the first 4 MiB of the user area) to the stick and into the
# meter (/data/opendm858, where System > Starts with in the settings finds it). Our loader goes
# in only if that copy in the meter was kept: it boots the recovery slot whatever the flags say,
# so the stock comes back only with the stock loader. The p6 magic (ANDROID!) and the p9 flag,
# which make it the default, are well known and come back with Starts with: Stock.
#
# Files next to the GEL on the USB stick that change what happens:
#   opendm858-stock-default.txt  keep the stock as the default boot: no flag, and the stock
#                                loader stays (ours would boot OpenDM858 all the same)
#   opendm858-no-flag.txt        install only: touch neither misc nor the p6 magic
#   opendm858-no-loader.txt      keep the stock loader (do not write sector 16)
product_name=DM2058

# test-boot-choice.sh runs this against files: DM858_TEST is the folder that stands in for the
# meter, and nothing reboots.
if [ -n "${DM858_TEST:-}" ]; then
	SRC=$DM858_TEST/tmp; MEDIA=$DM858_TEST/media_rw; DISK=$DM858_TEST/mmcblk0; RIGOL=$DM858_TEST/rigol/data
	export DM858_DEV=$DISK DM858_KEEP=$DM858_TEST/data/opendm858 DM858_UDISK=$DM858_TEST/udisk
else
	SRC=/mnt/tmp; MEDIA=/mnt/media_rw; DISK=/dev/block/mmcblk0; RIGOL=/rigol/data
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

IMG=$SRC/tools/opendm858-boot.img
emmc() { "${BASH:-sh}" "$SRC/tools/emmc-install.sh" "$@"; }

pct 5
[ -f "$IMG" ] || err "no image" 2
# without --yes it checks the image, the loader beside it and the slot, and writes nothing
emmc install "$IMG" || err "not a fitting image" 2

# backup: the things that cannot be restored by value + the stock /rigol/data folder
pct 20
if [ -n "$STICK" ] && [ ! -f "$STICK/opendm858-p10-stock-recovery.img" ]; then
	dd if=${DISK}p10 of="$STICK/opendm858-p10-stock-recovery.img" bs=1048576 2>/dev/null
fi
if [ -n "$STICK" ] && [ -d "$RIGOL" ] && [ ! -d "$STICK/opendm858-rigol-data-backup" ]; then
	mkdir -p "$STICK/opendm858-rigol-data-backup" 2>/dev/null && cp -a "$RIGOL"/. "$STICK/opendm858-rigol-data-backup/" 2>/dev/null || true
fi
pct 35
# the stock runs, so its loader belongs at sector 16: a power cut in an update can have left it in
# the spare place alone. This meter's own then goes on the stick; one that holds a copy already -
# another meter's, or an earlier one - keeps it, and this one goes next to it.
emmc loader restore --yes || err "loader write failed" 3
if [ -n "$STICK" ]; then
	S="$STICK/opendm858-stock-loader.img"
	[ -f "$S" ] && S="$STICK/opendm858-stock-loader-$(date +%Y%m%d-%H%M%S).img"
	dd if=$DISK of="$S" bs=1048576 count=4 2>/dev/null
fi

pct 55
emmc install "$IMG" --yes || err "write failed" 3

pct 75
# our loader and the flags; the flags alone where the loader is not wanted, or could not go in: the
# stock loader starts OpenDM858 by them
if [ -f "$STICK/opendm858-stock-default.txt" ]; then
	echo "the stock stays the default"
elif [ -f "$STICK/opendm858-no-flag.txt" ]; then
	[ -f "$STICK/opendm858-no-loader.txt" ] || emmc loader install "$SRC/tools/u-boot-sunxi-with-spl.bin" --yes \
		|| err "loader write failed" 3
elif [ -f "$STICK/opendm858-no-loader.txt" ]; then
	emmc switch recovery --yes || err "flags write failed" 3
else
	emmc default us --yes || emmc switch recovery --yes || err "loader write failed" 3
fi

pct 90
echo "done: $IMG"
# the stock's own install ends the same way: flag file, 100%, reboot
touch "$SRC/upgrade.txt" 2>/dev/null
pct 100
sync
sleep 1
[ -n "${DM858_TEST:-}" ] || reboot
