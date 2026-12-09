#!/bin/sh
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
#
# emmc-install.sh: put OpenDM858 into the stock loader's recovery slot (p10) of the DM858.
#
# The stock U-Boot (env in p5) knows two boot paths:
#   boot_normal  = sunxi_flash read 40007800 boot;     boota 40007800   (p6, stock)
#   boot_recovery= sunxi_flash read 40007800 recovery; boota 40007800   (p10, ours)
# so the stock system and its calibration (p15) stay untouched: the recovery slot is written,
# after being backed up. Boot selection with the stock loader: the recovery key at power-on
# (recovery_key_value 0x10..0x13 during bootdelay=2), the "boot-recovery" command in misc,
# or `adb reboot recovery`. Our falcon loader (`loader install`) replaces the stock loader at
# user-area sector 16 and boots the recovery slot whatever misc says; a copy of the stock
# loader is kept in /data/opendm858 first, and `default stock` puts it back.
#
# Runs on the device (busybox sh): stock via `adb push ... /sdcard && adb shell`,
# our firmware via scp + ssh. Everything is a dry run until --yes.
#
#   emmc-install.sh show                     what is in p10 and misc now (read-only)
#   emmc-install.sh backup [DIR]             p10 -> DIR (default: the UDISK volume)
#   emmc-install.sh install IMAGE [LOADER] [--yes]   the image to p10, after its loader: LOADER,
#                                            or the u-boot-sunxi-with-spl.bin next to IMAGE, is kept
#                                            in /data/opendm858 and put at sector 16 first when ours
#                                            is there and differs, or the one there is broken (a stock
#                                            loader stays). The loader it replaces is kept until the
#                                            new one reads back; one that does not take is put back.
#                                            The slot is kept in /data/opendm858 too, then written
#                                            with the flags at the stock meanwhile and its header
#                                            last, so no power cut leaves a half image that boots; one
#                                            that does not read back is undone. Without a loader the
#                                            image must suit the one at sector 16
#   emmc-install.sh restore BACKUP [--yes]   put an earlier p10 back
#   emmc-install.sh switch recovery|normal|--yes   set/clear the boot-recovery command in misc
#   emmc-install.sh default us|stock [--yes] the persistent choice: every power-on boots OpenDM858
#                                            (us) or the stock (stock). `us` sets the misc
#                                            boot-recovery command AND breaks the magic of the
#                                            stock boot image in p6 ("ANDROID!" -> "OPEN858!") so
#                                            the loader's normal path fails its check and falls
#                                            through to the recovery slot - the OOS switch trick -
#                                            and puts our loader at sector 16 if a copy of it is
#                                            kept; `stock` undoes both, and puts the stock loader
#                                            back from its backup when ours is there, or a broken
#                                            one (refused without a backup). The magic is the
#                                            well-known "ANDROID!".
#   emmc-install.sh loader show              what sits at user-area sector 16, where the R40 boot
#                                            ROM loads the loader from: the stock loader or ours
#   emmc-install.sh loader backup [DIR]      the first 4 MiB of the user area (the loader) -> DIR
#   emmc-install.sh loader install IMG [--yes]  our falcon U-Boot to sector 16, after keeping a
#                                            copy of the stock loader in /data/opendm858
#   emmc-install.sh loader restore [FILE] [--yes]  the stock loader back: from the kept copy, or
#                                            FILE (opendm858-stock-loader.img from the install
#                                            stick). Only from sector 16 on: the partition table
#                                            in sectors 0-13 stays as it is
#
# A release is a boot image and its loader: the image puts each part where its header says (U-Boot's
# sunxi addresses, kernel/sunxi/layout.env), and the loader reads the header. `install` takes the
# loader along, so one command updates a meter, with the release's two files in one folder:
#   emmc-install.sh install opendm858-boot.img --yes
#
set -eu

# The stock toybox has the nodes under /dev/block; our own system's devtmpfs has them in
# /dev. Pick whichever exists so the script runs on both systems.
DEV=/dev/block/mmcblk0
[ -b ${DEV}p10 ] || DEV=/dev/mmcblk0
# test-boot-choice.sh runs the script against files: DM858_DEV is the fake device (its partitions
# are the files beside it, DEVp6 ...), DM858_KEEP and DM858_UDISK the fake folders
[ -n "${DM858_DEV:-}" ] && DEV=$DM858_DEV
P6=${DEV}p6
P9=${DEV}p9
P10=${DEV}p10
P15=${DEV}p15
# the folder in the meter that keeps the two loaders; the System menu's boot choice reads it too
KEEP=${DM858_KEEP:-/data/opendm858}
YES=""
[ "${2:-}" = "--yes" ] || [ "${3:-}" = "--yes" ] || [ "${4:-}" = "--yes" ] && YES=1

say() { echo "emmc-install: $*"; }
die() { echo "emmc-install: $*" >&2; exit 1; }

# the UDISK volume (p1, vfat) is where backups go on both systems
udisk() {
	[ -n "${DM858_UDISK:-}" ] && { echo "$DM858_UDISK"; return; }
	for d in /data/media/sdcard /udisk /mnt/udisk; do
		[ -d "$d" ] && [ -w "$d" ] && { echo "$d"; return; }
	done
	mkdir -p /mnt/udisk 2>/dev/null || true
	mount -t vfat ${DEV}p1 /mnt/udisk 2>/dev/null || true
	[ -d /mnt/udisk ] && echo /mnt/udisk
}

need_root() { [ -n "${DM858_DEV:-}" ] || [ "$(id -u)" = 0 ] || die "run as root"; }

# The loader at user-area sector 16 (8 KiB), and its backups: the first 4 MiB of the user area.
# Ours is a mainline U-Boot SPL ("eGON.BT0" at 4, "SPL" at 0x14); the stock boot0 is a sunxi
# loader without "SPL". A loader whose checksum fails is broken: a write that stopped half way, or a
# damaged file - the boot ROM skips it and waits on USB (FEL). A backup goes back only from sector 16
# on: the partition table (the MBR in sector 0, the 13 extended records in sectors 1-13) stays as it
# is, whatever the file holds there.
loader_kind() { # IMAGE [OFFSET of the loader in it, default sector 16]: ours, stock, broken or none
	at=${2:-8192}
	dd if="$1" bs=1 skip=$((at + 4)) count=8 2>/dev/null | grep -q eGON.BT0 || { echo none; return; }
	egon_ok "$1" "$at" || { echo broken; return; }
	dd if="$1" bs=1 skip=$((at + 20)) count=3 2>/dev/null | grep -q SPL && echo ours || echo stock
}

# The boot ROM's own check of a loader (eGON) at OFFSET of IMAGE: its length (at 0x10) of 32-bit
# words, with the checksum field (at 0xc) counted as 0x5F0A6C39, adds up to that checksum. Summed in
# 16-bit halves, as the stock shell counts in 32 bits; without od the header alone has to do.
egon_ok() { # IMAGE OFFSET
	command -v od >/dev/null 2>&1 || return 0
	set -- "$1" "$2" $(dd if="$1" bs=1 skip=$(($2 + 12)) count=8 2>/dev/null | od -An -tu2 -v)
	[ $# = 6 ] || return 1
	eg_clo=$3 eg_chi=$4 eg_len=$(($5 + $6 * 65536))
	[ "$eg_len" -ge 512 ] && [ "$eg_len" -le 65536 ] && [ $((eg_len % 512)) = 0 ] || return 1
	eg_lo=0 eg_hi=0 eg_n=0
	for eg_w in $(dd if="$1" bs=512 skip=$(($2 / 512)) count=$((eg_len / 512)) 2>/dev/null | od -An -tu2 -v); do
		if [ $((eg_n % 2)) = 0 ]; then eg_lo=$((eg_lo + eg_w)); else eg_hi=$((eg_hi + eg_w)); fi
		eg_n=$((eg_n + 1))
	done
	[ "$eg_n" = $((eg_len / 2)) ] || return 1
	# the checksum field counts as 0x5F0A6C39: 24330 and 27705
	eg_lo=$((eg_lo - eg_clo + 27705)) eg_hi=$((eg_hi - eg_chi + 24330))
	eg_hi=$(((eg_hi + eg_lo / 65536) % 65536)) eg_lo=$((eg_lo % 65536))
	[ "$eg_lo" = "$eg_clo" ] && [ "$eg_hi" = "$eg_chi" ]
}

# Whether our falcon loader boots IMAGE: its header's addresses as uboot/dm858-falcon.h checks them -
# each part 4 KiB aligned, inside the RAM the boot may use and apart from the others, the zImage
# below 0x48000000 (the same numbers: check-layout.sh holds them to that file). Read in 16-bit
# halves, as the stock shell counts in 32 bits; an address or size from 2 GiB up is wrong anyway.
FALCON_RAM_LO=0x40000000
FALCON_RAM_HI=0x4a000000
FALCON_ZIMAGE_HI=0x48000000
falcon_takes() { # IMAGE
	set -- $(dd if="$1" bs=1 skip=8 count=32 2>/dev/null | od -An -tu2 -v)
	[ $# = 16 ] || return 1
	ft_v=""
	while [ $# -ge 2 ]; do
		[ "$2" -lt 32768 ] || return 1
		ft_v="$ft_v $(($1 + $2 * 65536))"
		shift 2
	done
	# kernel size and address, ramdisk size and address, DTB size and address, tags, page
	set -- $ft_v
	ft_page=$8
	[ "$ft_page" = 0 ] && ft_page=2048
	case $ft_page in 512|1024|2048|4096|8192|16384) ;; *) return 1 ;; esac
	ft_k=$2 ft_kl=$((($1 + ft_page - 1) / ft_page * ft_page))
	ft_r=$4 ft_rl=$((($3 + ft_page - 1) / ft_page * ft_page))
	ft_d=$6 ft_dl=$((($5 + ft_page - 1) / ft_page * ft_page))
	ft_inside $ft_k $ft_kl $((FALCON_ZIMAGE_HI)) && ft_inside $ft_r $ft_rl $((FALCON_RAM_HI)) \
		&& ft_inside $ft_d $ft_dl $((FALCON_RAM_HI)) && ft_apart $ft_k $ft_kl $ft_r $ft_rl \
		&& ft_apart $ft_k $ft_kl $ft_d $ft_dl && ft_apart $ft_r $ft_rl $ft_d $ft_dl
}
ft_inside() { # AT LEN HI
	[ "$2" -gt 0 ] && [ $(($1 % 4096)) = 0 ] && [ "$1" -ge $((FALCON_RAM_LO)) ] && [ "$1" -lt "$3" ] \
		&& [ "$2" -le $(($3 - $1)) ]
}
ft_apart() { # A ALEN B BLEN
	[ $(($1 + $2)) -le "$3" ] || [ $(($3 + $4)) -le "$1" ]
}

# a stock loader backup: at least 4 MiB (a whole eMMC dump will do) with the stock loader at sector 16
is_stock_backup() {
	[ -f "$1" ] && [ $(($(wc -c < "$1"))) -ge 4194304 ] && [ "$(loader_kind "$1")" = stock ]
}

# the first good stock loader backup: FILE if given, else the kept copy and the earlier names
find_stock_backup() {
	if [ -n "${1:-}" ]; then
		is_stock_backup "$1" || die "$1 is no stock loader backup (4 MiB, the stock loader at sector 16)"
		echo "$1"
		return
	fi
	ud=$(udisk)
	for f in "$KEEP/opendm858-stock-loader.img" "$KEEP/dm858-stock-loader-latest.img" \
		"$ud/dm858-stock-loader-latest.img" "$ud/opendm858-stock-loader.img"; do
		is_stock_backup "$f" && { echo "$f"; return; }
	done
	die "no stock loader backup in the meter: loader restore FILE (opendm858-stock-loader.img from the install stick)"
}

# the loader part of a backup back to sector 16 on, read back
restore_loader() {
	dd if="$1" of=$DEV bs=512 skip=16 seek=16 count=8176 conv=notrunc 2>/dev/null
	sync
	[ "$(loader_kind $DEV)" = stock ] || die "the stock loader did not take: sector 16 reads $(loader_kind $DEV)"
}

# this meter's stock loader kept in $KEEP before ours replaces it; refreshed (a stock update may
# have changed it) and read back, or nothing is written
keep_stock_loader() {
	mkdir -p "$KEEP" 2>/dev/null || true
	dd if=$DEV of="$KEEP/opendm858-stock-loader.new" bs=1048576 count=4 2>/dev/null \
		&& mv "$KEEP/opendm858-stock-loader.new" "$KEEP/opendm858-stock-loader.img" \
		&& is_stock_backup "$KEEP/opendm858-stock-loader.img" \
		|| die "cannot keep a copy of the stock loader in $KEEP: nothing written"
	say "stock loader kept in $KEEP/opendm858-stock-loader.img"
}

# partition size in bytes: blockdev where it exists (stock toybox), sysfs otherwise (our
# busybox system has no blockdev)
part_size() {
	# a plain file stands in for it in test-boot-choice.sh
	[ -f "$1" ] && { wc -c < "$1" | tr -d ' '; return; }
	blockdev --getsize64 "$1" 2>/dev/null && return
	echo $(( $(cat "/sys/class/block/$(basename "$1")/size" 2>/dev/null || echo 0) * 512 ))
}

sector_dump() { # offset-in-partition, count
	dd if="$1" bs=512 skip="$2" count="$3" 2>/dev/null
}

# bytes as text, a dot for each one that is not printable ASCII: a plain range, as the stock
# toolbox's tr and busybox's take no [:print:] class after -c
printable() { tr -c ' -~' '.'; }

# LEN bytes of FILE from byte OFFSET (a multiple of 512) to stdout: the whole sectors, then the rest
bytes_at() { # FILE OFFSET LEN
	{ dd if="$1" bs=512 skip=$(($2 / 512)) count=$(($3 / 512)) 2>/dev/null
	  dd if="$1" bs=1 skip=$(($2 + $3 / 512 * 512)) count=$(($3 % 512)) 2>/dev/null; }
}
md5() { md5sum | cut -d' ' -f1; }
# DEVICE holds FILE at OFFSET, byte for byte (from byte FROM of both, a multiple of 512) - read from
# the eMMC, not from the page cache
holds() { # DEVICE OFFSET FILE [FROM]
	sync
	{ echo 3 > /proc/sys/vm/drop_caches; } 2>/dev/null || true
	h_from=${4:-0}
	h_len=$(($(wc -c < "$3") - h_from))
	[ "$(bytes_at "$1" $(($2 + h_from)) $h_len | md5)" = "$(bytes_at "$3" "$h_from" $h_len | md5)" ]
}

# Whether the flags send the stock loader to the recovery slot: either misc copy, or the p6 magic
flags_on() {
	[ "$(dd if=$P9 bs=1 count=13 2>/dev/null)" = boot-recovery ] \
		|| [ "$(dd if=$P9 bs=1 skip=16384 count=13 2>/dev/null)" = boot-recovery ] \
		|| [ "$(dd if=$P6 bs=1 count=8 2>/dev/null)" = OPEN858! ]
}

# The flags on or off, in the order that boots one system or the other at every step: on - misc,
# then the p6 magic; off - the p6 magic, then misc
flags_set() { # on|off
	if [ "$1" = on ]; then
		printf 'boot-recovery' | dd of=$P9 bs=512 seek=0 conv=notrunc 2>/dev/null
		printf 'boot-recovery' | dd of=$P9 bs=512 seek=32 conv=notrunc 2>/dev/null
		printf 'OPEN858!' | dd of=$P6 bs=512 seek=0 conv=notrunc 2>/dev/null
	else
		printf 'ANDROID!' | dd of=$P6 bs=512 seek=0 conv=notrunc 2>/dev/null
		dd if=/dev/zero of=$P9 bs=512 seek=0 count=1 conv=notrunc 2>/dev/null
		dd if=/dev/zero of=$P9 bs=512 seek=32 count=1 conv=notrunc 2>/dev/null
	fi
	sync
}

# IMAGE into p10 so that no power cut leaves a half-written image that boots: the header sector
# blanked, the rest written and read back, the header sector last and read back. Stopped anywhere
# with the flags clear, both loaders boot the stock (p6) - our U-Boot's bootcmd and the stock
# loader's normal path - while the slot holds no image.
put_image() { # IMAGE
	dd if=/dev/zero of=$P10 bs=512 count=1 conv=notrunc 2>/dev/null && sync \
		&& dd if="$1" of=$P10 bs=512 skip=1 seek=1 conv=notrunc 2>/dev/null && holds $P10 0 "$1" 512 \
		&& dd if="$1" of=$P10 bs=512 count=1 conv=notrunc 2>/dev/null && holds $P10 0 "$1"
}

# The loader that comes with an image, before the image: kept in the meter, where the boot choice
# takes it from, and put at sector 16 when ours is there and differs, so the meter boots with the
# loader of the system it runs - a stock loader stays, the owner's choice; a broken one is replaced.
# What sector 16 held is kept first and deleted once the new loader reads back; a write that does
# not take is undone.
take_loader() { # LOADER
	ub=$1
	mkdir -p "$KEEP" 2>/dev/null || true
	{ cp "$ub" "$KEEP/u-boot-sunxi-with-spl.new" && mv "$KEEP/u-boot-sunxi-with-spl.new" "$KEEP/u-boot-sunxi-with-spl.bin" \
		&& cmp -s "$ub" "$KEEP/u-boot-sunxi-with-spl.bin"; } 2>/dev/null \
		|| die "cannot keep $ub in $KEEP: nothing written"
	now=$(loader_kind $DEV)
	if [ "$now" = stock ]; then
		say "loader: the stock loader at sector 16 stays; $ub kept for the boot choice"
		return
	fi
	if [ "$now" = ours ] && holds $DEV 8192 "$ub"; then
		say "loader: sector 16 holds $ub already"
		return
	fi
	bak=$KEEP/opendm858-loader-before-update.bin
	{ bytes_at $DEV 8192 $(($(wc -c < "$ub"))) > "$bak" && holds $DEV 8192 "$bak"; } 2>/dev/null \
		|| die "cannot keep the loader it replaces ($bak): nothing written"
	dd if="$ub" of=$DEV bs=1024 seek=8 conv=notrunc 2>/dev/null || true
	if holds $DEV 8192 "$ub"; then
		rm -f "$bak"
		say "loader: $ub at sector 16"
		return
	fi
	dd if="$bak" of=$DEV bs=1024 seek=8 conv=notrunc 2>/dev/null || true
	if holds $DEV 8192 "$bak"; then
		rm -f "$bak"
		die "the loader did not take; the previous one is back at sector 16 - nothing else written"
	fi
	die "the loader did not take, and the previous one could not be put back: it is in $bak. Put it back before switching off: emmc-install.sh loader install $bak --yes"
}

cmd_show() {
	need_root
	say "p6 (stock boot) first bytes:  $(sector_dump $P6 0 1 | dd bs=1 count=8 2>/dev/null | printable)"
	say "p10 (recovery) first bytes:  $(sector_dump $P10 0 1 | dd bs=1 count=8 2>/dev/null | printable)"
	say "p10 size: $(part_size $P10) bytes"
	say "misc command at 0:     $(sector_dump $P9 0 1 | dd bs=1 count=32 2>/dev/null | printable)"
	say "misc command at 16KiB: $(sector_dump $P9 32 1 | dd bs=1 count=32 2>/dev/null | printable)"
	md5sum $P6 $P10 2>/dev/null || true
}

cmd_backup() {
	need_root
	dir="${1:-$(udisk)}"
	[ -d "$dir" ] || die "no backup directory"
	stamp=$(date +%Y%m%d-%H%M%S 2>/dev/null || echo now)
	out="$dir/dm858-p10-recovery-$stamp.img"
	say "backing up p10 to $out"
	dd if=$P10 of="$out" bs=1048576 2>/dev/null
	md5sum $P10 "$out"
	say "keep this file: it is the stock recovery slot"
}

cmd_install() {
	need_root
	img="${1:-}"
	ub="${2:-}"
	[ "$ub" = --yes ] && ub=""
	[ -n "$img" ] || die "install needs the boot image"
	[ -f "$img" ] || die "no such image: $img"
	[ "$(dd if="$img" bs=1 count=8 2>/dev/null)" = "ANDROID!" ] || die "$img is not an Android boot image"
	psz=$(part_size $P10)
	isz=$(($(wc -c < "$img")))
	[ "$isz" -le "$psz" ] || die "image $isz bytes does not fit p10 ($psz)"
	# its loader: the one named, or the one next to the image; checked before anything is written
	if [ -n "$ub" ]; then
		[ -f "$ub" ] || die "no such loader: $ub"
	else
		ub=$(dirname "$img")/u-boot-sunxi-with-spl.bin
		[ -f "$ub" ] || ub=""
	fi
	[ -z "$ub" ] || [ "$(loader_kind "$ub" 0)" = ours ] \
		|| die "$ub is not the OpenDM858 loader, or it is damaged (the boot ROM's checksum): nothing written"
	now=$(loader_kind $DEV)
	# without its loader the image must suit the one at sector 16
	if [ -z "$ub" ]; then
		case "$now" in
		ours) falcon_takes "$img" \
			|| die "the loader at sector 16 does not boot $img: put the u-boot-sunxi-with-spl.bin of its release next to it" ;;
		stock) ;;
		*) die "sector 16 holds a loader the boot ROM refuses: install with the u-boot-sunxi-with-spl.bin next to the image" ;;
		esac
	fi
	# the flags go to the stock while the slot is written: p6 must hold the stock boot image
	flags=
	if flags_on; then
		case "$(dd if=$P6 bs=1 count=8 2>/dev/null)" in
		ANDROID!|OPEN858!) flags=1 ;;
		*) die "$P6 holds no stock boot image: nothing written" ;;
		esac
	fi
	prev=$KEEP/opendm858-p10-backup.img
	if [ -z "$YES" ]; then
		if [ -z "$ub" ]; then
			say "DRY RUN: no u-boot-sunxi-with-spl.bin next to the image: the $now loader at sector 16 stays"
		elif [ "$now" = stock ]; then
			say "DRY RUN: would keep $ub in $KEEP for the boot choice; the stock loader at sector 16 stays"
		else
			say "DRY RUN: would keep $ub in $KEEP and put it at sector 16 first (now: the $now loader), if it differs"
		fi
		say "DRY RUN: would keep p10 in $prev, and write $img ($isz bytes) to it$([ -n "$flags" ] && echo ", the flags at the stock meanwhile")"
		say "re-run with --yes to do it"
		return
	fi
	# the slot as it is, kept in the meter: what goes back when the image does not take
	mkdir -p "$KEEP" 2>/dev/null || true
	{ dd if=$P10 of="$prev.new" bs=1048576 2>/dev/null && mv "$prev.new" "$prev" && holds $P10 0 "$prev"; } 2>/dev/null \
		|| die "cannot keep the slot's content in $prev: nothing written"
	if [ -n "$ub" ]; then
		take_loader "$ub"
	else
		say "loader: no u-boot-sunxi-with-spl.bin next to the image - the $now loader at sector 16 stays"
	fi
	[ -n "$(udisk)" ] && cmd_backup "$(udisk)"
	say "writing $img to p10: the flags at the stock meanwhile, the header last"
	[ -z "$flags" ] || flags_set off
	if put_image "$img"; then
		[ -z "$flags" ] || flags_set on
	elif holds $P10 0 "$prev" || put_image "$prev"; then
		[ -z "$flags" ] || flags_set on
		die "$img did not take: the slot holds what it held before"
	else
		die "$img did not take, nor what the slot held before ($prev): the meter starts the stock until an install takes"
	fi
	say "p10 holds $img (read back)"
	say "done. Boot it with: reboot recovery   (or hold the recovery key at power-on)"
}

cmd_restore() {
	need_root
	img="${1:-}"
	[ -f "$img" ] || die "no such backup: $img"
	if [ -z "$YES" ]; then
		say "DRY RUN: would write $img back to p10; re-run with --yes"
		return
	fi
	dd if="$img" of=$P10 bs=1048576 2>/dev/null
	sync
	say "p10 restored"
}

cmd_switch() {
	need_root
	what="${1:-}"
	case "$what" in
	recovery)
		[ -z "$YES" ] && { say "DRY RUN: would write 'boot-recovery' to misc (offset 0 and 16KiB); --yes"; return; }
		printf 'boot-recovery' | dd of=$P9 bs=512 seek=0 conv=notrunc 2>/dev/null
		printf 'boot-recovery' | dd of=$P9 bs=512 seek=32 conv=notrunc 2>/dev/null
		say "misc set: boot-recovery (both candidate offsets)"
		;;
	normal)
		[ -z "$YES" ] && { say "DRY RUN: would clear the misc boot command; --yes"; return; }
		dd if=/dev/zero of=$P9 bs=512 seek=0 count=1 conv=notrunc 2>/dev/null
		dd if=/dev/zero of=$P9 bs=512 seek=32 count=1 conv=notrunc 2>/dev/null
		say "misc cleared: normal boot"
		;;
	*)	die "switch wants recovery or normal" ;;
	esac
}

# The persistent default-boot flag. `us`: the misc command AND the boot image magic in p6
# ("ANDROID!" -> "OPEN858!") so the loader's normal path fails its check and falls through to
# the recovery slot (the OOS switch trick). `stock` restores the magic and clears misc - the
# original bytes are the well-known "ANDROID!", so nothing needs keeping.
cmd_default() {
	need_root
	what="${1:-}"
	cur=$(dd if=$P6 bs=1 count=8 2>/dev/null)
	# the flags are written in place: p6 must hold the stock boot image
	case "$cur" in ANDROID!|OPEN858!) ;; *) die "$P6 holds no stock boot image (magic: $cur)" ;; esac
	now=$(loader_kind $DEV)
	case "$what" in
	us)
		# our falcon loader too, if a copy is kept: it boots the recovery slot whatever the flags say
		ub=$(udisk)/u-boot-sunxi-with-spl.bin
		[ -f "$ub" ] || ub=$KEEP/u-boot-sunxi-with-spl.bin
		[ -f "$ub" ] && [ "$(loader_kind "$ub" 0)" != ours ] && die "$ub is not the OpenDM858 loader"
		if [ -z "$YES" ]; then
			say "DRY RUN: would set misc boot-recovery and change p6 magic $cur -> OPEN858!$([ -f "$ub" ] && echo ", and put $ub at sector 16 (now: $now)"); --yes"
			return
		fi
		[ -f "$ub" ] && [ "$now" = stock ] && keep_stock_loader
		# the flags first: stopped half way, the stock loader boots OpenDM858 by them
		flags_set on
		if [ -f "$ub" ]; then
			dd if="$ub" of=$DEV bs=1024 seek=8 conv=notrunc 2>/dev/null
			sync
			say "loader: our U-Boot at sector 16"
		fi
		say "default boot: OpenDM858 (misc=boot-recovery, p6 magic=$(dd if=$P6 bs=1 count=8 2>/dev/null))"
		;;
	stock)
		# our loader boots the recovery slot whatever the flags say: with it at sector 16 - or a
		# loader the boot ROM refuses - the stock loader has to come back, from its backup;
		# refused without one
		bak=""
		if [ "$now" != stock ]; then bak=$(find_stock_backup) || exit 1; fi
		if [ -z "$YES" ]; then
			say "DRY RUN: would $([ -n "$bak" ] && echo "restore the stock loader from $bak, ")restore p6 magic ($cur -> ANDROID!) and clear misc; --yes"
			return
		fi
		# the loader first: stopped half way, the stock loader boots OpenDM858 by the flags
		if [ -n "$bak" ]; then
			restore_loader "$bak"
			say "loader: stock loader restored from $bak (sector 16 on)"
		fi
		flags_set off
		say "default boot: stock (p6 magic=$(dd if=$P6 bs=1 count=8 2>/dev/null), misc cleared)"
		say "switch the meter off and on: a restart out of OpenDM858 can leave the stock's screen dark"
		;;
	*)	die "default wants us or stock" ;;
	esac
}

# The loader at user-area sector 16 (8 KiB): the R40 boot ROM loads it from there (it ignores the
# eMMC boot partitions). `loader install` puts our falcon U-Boot there after keeping a copy of the
# stock loader in /data/opendm858; `loader restore` puts the stock one back. mmc-bootcfg (in our
# initramfs) shows the boot source the boot ROM is told to use (EXT_CSD[179]).
#   loader show            what sits at sector 16 now, and the boot source
#   loader backup [DIR]    the first 4 MiB of the user area to DIR (the UDISK volume by default)
#   loader install IMG     our u-boot-sunxi-with-spl.bin to sector 16
#   loader restore [FILE]  the stock loader back, from sector 16 on
bootcfg() {
	[ -x /sbin/mmc-bootcfg ] || die "no /sbin/mmc-bootcfg (boot the OpenDM858 system)"
	/sbin/mmc-bootcfg "$@"
}

cmd_loader() {
	need_root
	what="${1:-}"
	now=$(loader_kind $DEV)
	case "$what" in
	show)
		say "user area sector 16 (what the R40 boot ROM starts): the $now loader ($(sector_dump $DEV 16 1 | dd bs=1 count=16 2>/dev/null | printable))"
		[ -x /sbin/mmc-bootcfg ] && bootcfg show $DEV || true
		;;
	backup)
		dir="${2:-$(udisk)}"
		[ -d "$dir" ] || die "no backup directory"
		stamp=$(date +%Y%m%d-%H%M%S 2>/dev/null || echo now)
		out="$dir/dm858-stock-loader-$stamp.img"
		say "backing up the first 4 MiB of the user area (the $now loader) to $out"
		dd if=$DEV of="$out" bs=1048576 count=4 2>/dev/null
		md5sum "$out"
		if [ "$now" = stock ]; then
			say "keep this file: loader restore puts it back"
		else
			say "warn: sector 16 holds the $now loader - this is no stock loader backup"
		fi
		;;
	install)
		img="${2:-}"
		[ -n "$img" ] || die "loader install needs u-boot-sunxi-with-spl.bin"
		[ -f "$img" ] || die "$img not found"
		[ "$(loader_kind "$img" 0)" = ours ] || die "$img is not the OpenDM858 loader (a mainline U-Boot SPL), or it is damaged"
		if [ -z "$YES" ]; then
			say "DRY RUN: would keep a copy of the $now loader and write $img ($(wc -c < "$img" | tr -d ' ') bytes) to $DEV sector 16; --yes"
			return
		fi
		if [ "$now" = stock ]; then
			keep_stock_loader
			# and on the UDISK volume, where the boot choice looks too
			ud=$(udisk)
			[ -n "$ud" ] && cp "$KEEP/opendm858-stock-loader.img" "$ud/dm858-stock-loader-latest.img" 2>/dev/null || true
		fi
		dd if="$img" of=$DEV bs=1024 seek=8 conv=notrunc 2>/dev/null || true
		holds $DEV 8192 "$img" \
			|| die "$img did not take at sector 16 (it reads $(loader_kind $DEV)): run this again before switching off"
		mkdir -p "$KEEP" 2>/dev/null || true
		cp "$img" "$KEEP/u-boot-sunxi-with-spl.bin" 2>/dev/null || true
		say "our U-Boot is at user area sector 16 (the R40 boot ROM boots it from there)"
		;;
	restore)
		f="${2:-}"
		[ "$f" = "--yes" ] && f=""
		bak=$(find_stock_backup "$f") || exit 1
		if [ -z "$YES" ]; then
			say "DRY RUN: would restore the stock loader from $bak (sector 16 on: the partition table stays); --yes"
			return
		fi
		restore_loader "$bak"
		say "stock loader restored from $bak; the flags decide now (default stock for the stock)"
		;;
	*)	die "loader wants show, backup, install or restore" ;;
	esac
}

case "${1:-}" in
show)     cmd_show ;;
backup)   cmd_backup "${2:-}" ;;
install)  cmd_install "${2:-}" "${3:-}" ;;
restore)  cmd_restore "${2:-}" ;;
switch)   cmd_switch "${2:-}" ;;
default)  cmd_default "${2:-}" ;;
loader)   cmd_loader "${2:-}" "${3:-}" ;;
*)	sed -n '3,/^set -eu/p' "$0" | grep '^#' | sed 's/^# \{0,1\}//'; exit 1 ;;
esac
