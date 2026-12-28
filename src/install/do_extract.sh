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
# stock or OpenDM858 to start, wherever it comes. What these two replace is backed up first, with
# the meter's factory data, next to the update file: every copy is read back, and without a whole
# one the install stops before it changes anything. The stock loader (the first 4 MiB of the user
# area) also goes into the meter (/data/opendm858, where System > Starts with in the settings finds
# it). Our loader goes in only if that copy was kept: it boots nothing but the recovery slot, so
# the stock comes back only with the stock loader.
#
# Files next to the update file that change what happens:
#   opendm858-stock-default.txt  keep the stock as the default boot: its loader stays (ours would
#                                boot OpenDM858 all the same)
#   opendm858-no-loader.txt      keep the stock loader, which starts OpenDM858 by the boot-recovery
#                                command in misc
product_name=DM2058

# test-boot-choice.sh runs this against files: DM858_TEST is the folder that stands in for the
# meter, and nothing reboots.
if [ -n "${DM858_TEST:-}" ]; then
	SRC=$DM858_TEST/tmp; MEDIA=$DM858_TEST/media_rw; DISK=$DM858_TEST/mmcblk0; RIGOL=$DM858_TEST/rigol/data
	export DM858_DEV=$DISK DM858_KEEP=$DM858_TEST/data/opendm858 DM858_UDISK=$DM858_TEST/udisk
else
	SRC=/mnt/tmp; MEDIA=/mnt/media_rw; DISK=/dev/block/mmcblk0; RIGOL=/rigol/data
fi

# progress for the updater's screen: a pure number, like the stock install reports, or the reason
# why it stops - without one that screen stays locked. A property holds 91 characters
pct() { setprop sys.rigol.upstate "$1" 2>/dev/null || true; echo "-- $1%"; }
err() { setprop sys.rigol.upstate "err:$1" 2>/dev/null || true; echo "err: $1"; exit "$2"; }
damaged() { err "The update file is damaged, nothing installed: copy it to the USB stick again" 2; }
no_backup() { err "No backup, so nothing installed: free 40 MB on the USB stick, or take another one" 5; }
failed() { err "OpenDM858 is not installed: opendm858-install.log next to the update file says why" 3; }

# the folder of the update file, for the log and the backups: the updater has the file's path in this
# property; started by hand it may have none, then the first one on a stick counts
GEL=$(getprop sys.rigol.gel_path 2>/dev/null)
[ -f "$GEL" ] || for GEL in "$MEDIA"/*/*.GEL; do [ ! -f "$GEL" ] || break; done
HERE=${GEL%/*}
exec >> "$HERE/opendm858-install.log" 2>&1 || no_backup
echo "---- OpenDM858 install, $(date)"

IMG=$SRC/tools/opendm858-boot.img
emmc() { "${BASH:-sh}" "$SRC/tools/emmc-install.sh" "$@"; }

pct 5
# the updater does not notice that it unpacked a damaged file: each one here has its sum in the update file
[ "$(cat "$SRC/tools/md5sums")" = "$(cd "$SRC" && md5sum shell/do_extract.sh tools/opendm858-boot.img \
	tools/u-boot-sunxi-with-spl.bin tools/emmc-install.sh)" ] || damaged

# The backups: a folder's files, or a partition, the whole or its first MiBs
copy() { # FROM TO [MIB]
	# (cp's word does not count: a stick keeps no owners)
	if [ -d "$1" ]; then cp -a "$1" "$2"; true; else dd if="$1" of="$2" bs=1048576 ${3:+count=$3}; fi 2>/dev/null
}
sum() { # PATH [MIB]
	if [ -d "$1" ]; then
		(cd "$1" && find . -type f | sort | while IFS= read -r f; do md5sum "$f"; done)
	else
		dd if="$1" bs=1048576 ${2:+count=$2} 2>/dev/null
	fi | md5sum
}
# what is read next comes from the stick, not from the page cache
uncached() { sync; { echo 3 > /proc/sys/vm/drop_caches; } 2>/dev/null || true; }

# A copy of PATH next to the update file, which gets its name once it is read back whole. One that is
# there already will do; another meter's stays, and this one goes next to it with the date in its name
NEW=$HERE/opendm858-backup.new
save() { # PATH NAME [END] [MIB]
	want=$(sum "$1" $4)
	for f in "$HERE/$2"*"$3"; do
		[ ! -e "$f" ] || [ "$(sum "$f" $4)" != "$want" ] || { echo "backup: $f is there"; return; }
	done
	f=$HERE/$2$3
	while [ -e "$f" ]; do f=$HERE/$2-$(date +%Y%m%d-%H%M%S)$3; done
	copy "$1" "$NEW" $4 && uncached && [ "$(sum "$NEW" $4)" = "$want" ] && mv "$NEW" "$f" && sync && [ -e "$f" ] \
		|| { rm -rf "$NEW"; echo "backup: $f did not take"; no_backup; }
	echo "backup: $f"
}

pct 20
rm -rf "$NEW"
# the recovery slot, while it holds the stock's image: OpenDM858's loads its kernel at another address
kernel_at() { dd if="$1" bs=4 skip=3 count=1 2>/dev/null | md5sum; }
if dd if=${DISK}p10 bs=8 count=1 2>/dev/null | grep -q ANDROID! \
	&& [ "$(kernel_at ${DISK}p10)" != "$(kernel_at "$IMG")" ]; then
	save ${DISK}p10 opendm858-p10-stock-recovery .img
fi
[ ! -d "$RIGOL" ] || save "$RIGOL" opendm858-rigol-data-backup
pct 35
# the stock runs, so its loader belongs at sector 16: a power cut in an update can have left it in
# the spare place alone
emmc loader restore --yes || failed
save $DISK opendm858-stock-loader .img 4

pct 55
# (it checks the image, the loader beside it and the slot before it writes)
emmc install "$IMG" --yes || failed

pct 75
# our loader; where it is not wanted, or could not go in, the stock loader starts OpenDM858 by the
# command in misc
if [ -f "$HERE/opendm858-stock-default.txt" ]; then
	echo "the stock stays the default"
elif [ -f "$HERE/opendm858-no-loader.txt" ]; then
	emmc switch recovery --yes || failed
else
	emmc default us --yes || emmc switch recovery --yes || failed
fi

pct 90
echo "done: $IMG"
# the stock's own install ends the same way: 100%, reboot
pct 100
sync
sleep 1
[ -n "${DM858_TEST:-}" ] || reboot
