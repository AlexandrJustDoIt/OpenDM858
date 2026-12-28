#!/bin/sh
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
#
# emmc-install.sh: put OpenDM858 into the stock loader's recovery slot (p10) of the DM858.
#
# The stock U-Boot (env in p5) knows two boot paths:
#   boot_normal  = sunxi_flash read 40007800 boot;     boota 40007800   (p6, stock)
#   boot_recovery= sunxi_flash read 40007800 recovery; boota 40007800   (p10, ours)
# so the stock system and its calibration (p15) stay untouched. Boot selection with the stock
# loader: the recovery key at power-on (recovery_key_value 0x10..0x13 during bootdelay=2), the
# "boot-recovery" command in misc, or `adb reboot recovery`. Our falcon loader boots the recovery
# slot whatever misc says, and nothing else.
#
# A power cut leaves one of the two systems to start, wherever it comes (docs/dm858-boot.md,
# Updating OpenDM858; the app does the same, src/app/meter/src/app/boot.rs):
# - the boot ROM starts the loader at user-area sector 16, or the spare copy at sector 256 when that
#   one fails its check. Only sector 16 ever gets ours, its first sector last, and only with the
#   stock loader whole in the spare place;
# - while the slot is written the stock stands in: its loader in both places, the flags at its system.
#
# Runs on the device: under our system via scp + ssh, under the stock via `adb push ... /sdcard &&
# adb shell`; do_extract.sh runs it from the update file. Everything is a dry run until --yes.
#
#   emmc-install.sh show                     what is in p10 and misc now (read-only)
#   emmc-install.sh backup [DIR]             p10 -> DIR (default: the UDISK volume)
#   emmc-install.sh install IMAGE [LOADER] [--yes]   the image to p10, and its loader - LOADER, or
#                                            the u-boot-sunxi-with-spl.bin next to IMAGE - into
#                                            /data/opendm858, and to sector 16 unless the stock
#                                            loader is there: that one stays. An image without a
#                                            loader keeps ours, if that boots it
#   emmc-install.sh restore BACKUP [--yes]   put an earlier p10 back
#   emmc-install.sh switch recovery|normal [--yes]   the flags alone, which say what the stock
#                                            loader starts: p10 (recovery) or the stock (normal).
#                                            They are the boot-recovery command in misc, which sends
#                                            it to p10, and the magic of the stock boot image in p6
#                                            ("ANDROID!" -> "OPEN858!"), which keeps it from the
#                                            stock system
#   emmc-install.sh default us|stock [--yes] the persistent choice: every power-on boots OpenDM858
#                                            (us: our loader, if a copy of it is kept, and the
#                                            flags) or the stock (stock: its loader and the flags)
#   emmc-install.sh loader show              what sits at user-area sector 16: the stock loader or
#                                            ours
#   emmc-install.sh loader backup [DIR]      the first 4 MiB of the user area (the loader) -> DIR
#   emmc-install.sh loader install IMG [--yes]  our falcon loader to sector 16, after keeping a
#                                            copy of the stock one in /data/opendm858
#   emmc-install.sh loader restore [FILE] [--yes]  the stock loader back: from the kept copy, its
#                                            spare place on the eMMC, or FILE
#                                            (opendm858-stock-loader.img from the install stick).
#                                            Only from sector 16 on: the partition table in sectors
#                                            0-13 stays as it is
#
# A release is a boot image and its loader: the image puts each part where its header says (U-Boot's
# sunxi addresses, src/install/layout.env), and the loader reads the header. `install` takes the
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
# the folder in the meter that keeps the two loaders; System > Starts with in the settings reads it too
KEEP=${DM858_KEEP:-/data/opendm858}
OURS=$KEEP/u-boot-sunxi-with-spl.bin
STOCK=$KEEP/opendm858-stock-loader.img
# the user area, in bytes: the two places the boot ROM looks for a loader, what a loader takes there
# (the stock boot0, or our SPL with its padding), and what a backup of the stock loader holds
FIRST=8192
SPARE=131072
PLACE=32768
HEAD=4194304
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

# dd onto the eMMC; when it returns, the data is out of every cache. The stock's dd knows no conv=:
# there sync writes the data, and the next journal entry of the file system on /data has the chip
# empty its own cache
CONV=
dd if=/dev/null of=/dev/null conv=notrunc 2>/dev/null && CONV=conv=notrunc,fsync
write() { # dd's arguments
	[ -z "$CONV" ] || { dd "$@" $CONV 2>/dev/null; return; }
	dd "$@" 2>/dev/null && sync && touch "${KEEP%/*}" && sync
}

need_root() { [ -n "${DM858_DEV:-}" ] || [ "$(id -u)" = 0 ] || die "run as root"; }

# The loader at OFFSET of IMAGE. Ours is a mainline U-Boot SPL ("eGON.BT0" at 4, "SPL" at 0x14); the
# stock boot0 is a sunxi loader without "SPL". A loader whose checksum fails is broken: a write that
# stopped half way, or a damaged file - the boot ROM skips it.
loader_kind() { # IMAGE OFFSET: ours, stock, broken or none
	dd if="$1" bs=1 skip=$(($2 + 4)) count=8 2>/dev/null | grep -q eGON.BT0 || { echo none; return; }
	egon_ok "$1" "$2" || { echo broken; return; }
	dd if="$1" bs=1 skip=$(($2 + 20)) count=3 2>/dev/null | grep -q SPL && echo ours || echo stock
}

# The boot ROM's own check of a loader (eGON) at OFFSET of IMAGE: its length (at 0x10) of 32-bit
# words, with the checksum field (at 0xc) counted as 0x5F0A6C39, adds up to that checksum. Without od
# the header alone has to do.
egon_ok() { # IMAGE OFFSET
	command -v od >/dev/null 2>&1 || return 0
	set -- "$1" "$2" $(dd if="$1" bs=1 skip=$(($2 + 12)) count=8 2>/dev/null | od -An -td4 -v)
	[ $# = 4 ] || return 1
	[ "$4" -ge 512 ] && [ "$4" -le 65536 ] && [ $(($4 % 512)) = 0 ] || return 1
	# (od's words, " 1  -2 3", as one sum)
	eg_sum=$(dd if="$1" bs=512 skip=$(($2 / 512)) count=$(($4 / 512)) 2>/dev/null | od -An -td4 -v | sed 's/  */+/g')
	[ $(((0 $eg_sum - 2 * $3 + 0x5F0A6C39) & 0xffffffff)) = 0 ]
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

# a stock loader backup: at least 4 MiB (a whole eMMC dump will do) with the stock loader in both places
is_stock_backup() {
	[ -f "$1" ] && [ $(($(wc -c < "$1"))) -ge $HEAD ] && [ "$(loader_kind "$1" $FIRST)" = stock ] \
		&& [ "$(loader_kind "$1" $SPARE)" = stock ]
}

# the stock loader backup to use: FILE if given, else the first good one - the kept copy, the earlier
# names, and this eMMC's own while the spare place holds the stock loader (kept first)
find_stock_backup() {
	if [ -n "${1:-}" ]; then
		is_stock_backup "$1" || die "$1 is no stock loader backup (4 MiB, the stock loader at sectors 16 and 256)"
		echo "$1"
		return
	fi
	ud=$(udisk)
	for f in "$STOCK" "$KEEP/dm858-stock-loader-latest.img" "$ud/dm858-stock-loader-latest.img" \
		"$ud/opendm858-stock-loader.img"; do
		is_stock_backup "$f" && { echo "$f"; return; }
	done
	[ "$(loader_kind $DEV $SPARE)" = stock ] \
		|| die "no stock loader backup in the meter: put opendm858-stock-loader.img from the install stick in $KEEP"
	[ -z "$YES" ] || keep_stock_loader >&2
	echo "$STOCK"
}

# this meter's stock loader kept in $KEEP: the first 4 MiB, with the loader from the first place that
# holds it whole in both. Refreshed (a stock update may have changed it) and checked, or nothing else
# is written
keep_stock_loader() {
	ks=$FIRST
	[ "$(loader_kind $DEV $FIRST)" = stock ] || ks=$SPARE
	mkdir -p "$KEEP" 2>/dev/null || true
	{
		bytes_at $DEV 0 $FIRST
		bytes_at $DEV $ks $PLACE
		bytes_at $DEV $((FIRST + PLACE)) $((SPARE - FIRST - PLACE))
		bytes_at $DEV $ks $PLACE
		bytes_at $DEV $((SPARE + PLACE)) $((HEAD - SPARE - PLACE))
	} | dd of="$STOCK.new" bs=65536 2>/dev/null && mv "$STOCK.new" "$STOCK" && sync && is_stock_backup "$STOCK" \
		|| die "cannot keep a copy of the stock loader in $KEEP: nothing written"
	say "stock loader kept in $STOCK"
}

# LOADER kept in the meter, where the boot choice takes ours from
keep_ours() { # LOADER
	mkdir -p "$KEEP" 2>/dev/null || true
	{ cp "$1" "$OURS.new" && mv "$OURS.new" "$OURS" && sync && cmp -s "$1" "$OURS"; } 2>/dev/null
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
	dd if="$1" bs=512 skip=$(($2 / 512)) count=$(($3 / 512)) 2>/dev/null
	[ $(($3 % 512)) = 0 ] || dd if="$1" bs=1 skip=$(($2 + $3 / 512 * 512)) count=$(($3 % 512)) 2>/dev/null
}
# what is read next comes from the eMMC, not from the page cache
uncached() { { echo 3 > /proc/sys/vm/drop_caches; } 2>/dev/null || true; }
# whether DEVICE has at AT the LEN bytes that FILE has from FROM on
holds() { # DEVICE AT FILE FROM LEN
	uncached
	[ "$(bytes_at "$1" "$2" "$5" | md5sum)" = "$(bytes_at "$3" "$4" "$5" | md5sum)" ]
}
# those bytes written there, and read back (AT and FROM are multiples of 512)
put() { # DEVICE AT FILE FROM LEN
	write if="$3" of="$1" bs=512 skip=$(($4 / 512)) seek=$(($2 / 512)) count=$((($5 + 511) / 512)) \
		&& holds "$@"
}
# the same so that a power cut leaves nothing half written that looks whole: the first sector blanked,
# the rest, then the first sector
put_whole() { # DEVICE AT FILE FROM LEN
	put "$1" "$2" /dev/zero 0 512 \
		&& put "$1" $(($2 + 512)) "$3" $(($4 + 512)) $(($5 - 512)) && put "$1" "$2" "$3" "$4" 512
}

# The loader that FILE has from FROM on to sector 16; before that everything behind its place as
# BACKUP, the stock's, has it: with the stock loader whole in the spare place the boot ROM finds one
# whole loader at every moment. What is there already is not written
put_loader() { # FILE FROM BACKUP
	pl=$((FIRST + PLACE))
	holds $DEV $pl "$3" $pl $((HEAD - pl)) || put $DEV $pl "$3" $pl $((HEAD - pl)) || return 1
	holds $DEV $FIRST "$1" "$2" $PLACE || put_whole $DEV $FIRST "$1" "$2" $PLACE
}
# The same with ours. Where it does not take, the stock's goes back, so that it is whole in both places
put_ours() { # LOADER BACKUP
	put_loader "$1" 0 "$2" && return
	put_loader "$2" $FIRST "$2" || true
	return 1
}

# Whether the flags send the stock loader to the recovery slot: the command in misc, or the p6 magic
flags_on() {
	dd if=$P9 bs=1 count=13 2>/dev/null | grep -q boot-recovery \
		|| dd if=$P6 bs=1 count=8 2>/dev/null | grep -q OPEN858!
}

# TEXT, LEN bytes as printf makes them, at the start of PARTITION, read back
flag() { # PARTITION LEN TEXT
	printf "$3" | write of="$1" bs=512 && uncached \
		&& [ "$(bytes_at "$1" 0 "$2" | md5sum)" = "$(printf "$3" | md5sum)" ]
}
# The flags to the recovery slot (on) or to the stock (off). The p6 magic breaks last and comes back
# first: broken without the command in misc it leaves the stock loader nothing to start. The zero
# belongs to the command: the loader compares it whole, and what it clears itself it fills with 0xff
flags_set() { # on|off
	# a second command at 16 KiB, where the stock loader does not look, goes
	if dd if=$P9 bs=1 skip=16384 count=13 2>/dev/null | grep -q boot-recovery; then
		put $P9 16384 /dev/zero 0 512 || return 1
	fi
	if [ "$1" = on ]; then
		flag $P9 14 'boot-recovery\000' && flag $P6 8 OPEN858!
	else
		flag $P6 8 ANDROID! && put $P9 0 /dev/zero 0 512
	fi
}
# They are written in place: p6 must hold the stock boot image
flags_can_change() {
	case "$(dd if=$P6 bs=1 count=8 2>/dev/null)" in
	ANDROID!|OPEN858!) ;;
	*) die "$P6 holds no stock boot image: nothing written" ;;
	esac
}
# The recovery slot is about to be the only thing the meter starts: it must hold an image our loader boots
slot_boots() { falcon_takes $P10 || die "p10 holds no image to start: install one first"; }

# IMAGE into p10. With our loader at sector 16, or one the boot ROM would refuse, LOADER goes there (the
# kept one without it); a stock loader stays: that was the owner's choice. Our loader has nothing to
# start while the slot is written, so the stock stands in: a power cut leaves the version before until
# the stock loader goes in, then the stock, and the new version once our loader is whole again.
put_slot() { # IMAGE LOADER (or "")
	isz=$(($(wc -c < "$1")))
	psz=$(part_size $P10)
	[ "$isz" -le "$psz" ] || die "image $isz bytes does not fit p10 ($psz)"
	now=$(loader_kind $DEV $FIRST)
	ub=$2
	bak=""
	if [ "$now" != stock ]; then
		if [ -z "$ub" ]; then
			ub=$OURS
			[ "$(loader_kind "$ub" 0)" = ours ] && falcon_takes "$1" \
				|| die "the loader in the meter does not boot $1: put the u-boot-sunxi-with-spl.bin of its release next to it"
		fi
		bak=$(find_stock_backup) || exit 1
	fi
	flags=""
	if [ -n "$bak" ] || flags_on; then
		flags_can_change
		flags=1
	fi
	if [ -z "$YES" ]; then
		say "DRY RUN: would write $1 ($isz bytes) to p10$([ -n "$flags" ] && echo ", the flags at the stock meanwhile")"
		if [ -n "$bak" ]; then
			say "DRY RUN: and $ub to sector 16 (now: $now), the stock loader from $bak meanwhile"
		else
			say "DRY RUN: the stock loader at sector 16 stays$([ -n "$ub" ] && echo "; $ub kept in $KEEP for the boot choice")"
		fi
		say "re-run with --yes to do it"
		return
	fi
	if [ -n "$2" ] && ! keep_ours "$2"; then
		# the stock loader starts the image without it; one kept from another release may not boot it, and goes
		{ [ -z "$bak" ] && rm -f "$OURS"; } 2>/dev/null || die "cannot keep $2 in $KEEP: nothing written"
		say "warn: cannot keep $2 in $KEEP: the boot choice has no loader of ours"
	fi
	say "writing $1 to p10$([ -n "$flags" ] && echo ", the flags at the stock meanwhile")"
	[ -z "$flags" ] || flags_set off || die "the flags did not take: nothing installed"
	[ -z "$bak" ] || put_loader "$bak" $FIRST "$bak" || die "the stock loader did not take: nothing installed"
	put_whole $P10 0 "$1" 0 $isz || die "$1 did not take: the meter starts the stock until an install does"
	if [ -n "$bak" ]; then
		put_ours "$ub" "$bak" || die "$ub did not take: the meter starts the stock until an install does"
		say "loader: $ub at sector 16"
	fi
	[ -z "$flags" ] || flags_set on || die "the flags did not take: run this again"
	# (copies that nothing reads)
	rm -f "$KEEP/opendm858-p10-backup.img" "$KEEP/opendm858-loader-before-update.bin" 2>/dev/null || true
	say "p10 holds $1 (read back)"
}

cmd_show() {
	need_root
	say "p6 (stock boot) first bytes:  $(sector_dump $P6 0 1 | dd bs=1 count=8 2>/dev/null | printable)"
	say "p10 (recovery) first bytes:  $(sector_dump $P10 0 1 | dd bs=1 count=8 2>/dev/null | printable)"
	say "p10 size: $(part_size $P10) bytes"
	say "p9 (misc) first bytes:  $(sector_dump $P9 0 1 | dd bs=1 count=32 2>/dev/null | printable)"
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
	# its loader: the one named, or the one next to the image
	if [ -n "$ub" ]; then
		[ -f "$ub" ] || die "no such loader: $ub"
	else
		ub=$(dirname "$img")/u-boot-sunxi-with-spl.bin
		[ -f "$ub" ] || ub=""
	fi
	[ -z "$ub" ] || [ "$(loader_kind "$ub" 0)" = ours ] \
		|| die "$ub is not the OpenDM858 loader, or it is damaged (the boot ROM's checksum): nothing written"
	put_slot "$img" "$ub"
	[ -z "$YES" ] || say "done. Boot it with: reboot recovery   (or hold the recovery key at power-on)"
}

cmd_restore() {
	need_root
	img="${1:-}"
	[ -f "$img" ] || die "no such backup: $img"
	# one that OpenDM858's loader does not boot, as the stock's own, is for a meter that starts the stock
	falcon_takes "$img" || { [ "$(loader_kind $DEV $FIRST)" = stock ] && ! flags_on; } \
		|| die "$img holds no OpenDM858, and the meter starts p10: default stock first"
	put_slot "$img" ""
}

cmd_switch() {
	need_root
	case "${1:-}" in
	recovery) slot_boots ;;
	normal) ;;
	*)	die "switch wants recovery or normal" ;;
	esac
	flags_can_change
	[ -n "$YES" ] || { say "DRY RUN: would point the flags at $1; --yes"; return; }
	flags_set "$([ "$1" = recovery ] && echo on || echo off)" || die "the flags did not take: run this again"
	say "the flags say $1 (misc, and the p6 magic: $(dd if=$P6 bs=1 count=8 2>/dev/null))"
}

# The persistent choice, by the loader and the flags
cmd_default() {
	need_root
	what="${1:-}"
	flags_can_change
	now=$(loader_kind $DEV $FIRST)
	case "$what" in
	us)
		slot_boots
		# our falcon loader, if a copy is kept: it boots the recovery slot whatever the flags say
		ub=""
		if [ -f "$OURS" ]; then
			[ "$(loader_kind "$OURS" 0)" = ours ] || die "$OURS is not the OpenDM858 loader"
			holds $DEV $FIRST "$OURS" 0 $PLACE || ub=$OURS
		fi
		if [ -z "$YES" ]; then
			say "DRY RUN: would point the flags at p10$([ -n "$ub" ] && echo ", and put $ub at sector 16 (now: $now)"); --yes"
			return
		fi
		if [ -n "$ub" ]; then
			[ "$now" != stock ] || keep_stock_loader
			bak=$(find_stock_backup) || exit 1
			put_ours "$ub" "$bak" || die "$ub did not take at sector 16: run this again"
			say "loader: ours at sector 16"
		fi
		flags_set on || die "the flags did not take: run this again"
		say "default boot: OpenDM858"
		;;
	stock)
		# our loader boots the recovery slot whatever the flags say: with it at sector 16 - or a
		# loader the boot ROM refuses - the stock loader has to come back; refused without a backup
		bak=""
		if [ "$now" != stock ]; then bak=$(find_stock_backup) || exit 1; fi
		if [ -z "$YES" ]; then
			say "DRY RUN: would point the flags at the stock$([ -n "$bak" ] && echo ", and restore its loader from $bak"); --yes"
			return
		fi
		flags_set off || die "the flags did not take: run this again"
		if [ -n "$bak" ]; then
			put_loader "$bak" $FIRST "$bak" || die "the stock loader did not take at sector 16: run this again"
			say "loader: stock loader restored from $bak (sector 16 on)"
		fi
		say "default boot: stock, from the next restart"
		;;
	*)	die "default wants us or stock" ;;
	esac
}

# The loader at user-area sector 16 alone: what it starts is up to the flags, or p10 when it is ours
cmd_loader() {
	need_root
	what="${1:-}"
	now=$(loader_kind $DEV $FIRST)
	case "$what" in
	show)
		say "user area sector 16 (what the R40 boot ROM starts): the $now loader ($(sector_dump $DEV 16 1 | dd bs=1 count=16 2>/dev/null | printable))"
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
		slot_boots
		if [ -z "$YES" ]; then
			say "DRY RUN: would write $img to $DEV sector 16 (now: the $now loader); --yes"
			return
		fi
		[ "$now" != stock ] || keep_stock_loader
		bak=$(find_stock_backup) || exit 1
		keep_ours "$img" || die "cannot keep $img in $KEEP: nothing written"
		put_ours "$img" "$bak" || die "$img did not take at sector 16: run this again"
		say "our loader is at user area sector 16 (the R40 boot ROM boots it from there)"
		;;
	restore)
		f="${2:-}"
		[ "$f" = "--yes" ] && f=""
		[ -n "$f" ] || [ "$now" != stock ] || { say "the stock loader is at sector 16"; return; }
		bak=$(find_stock_backup "$f") || exit 1
		if [ -z "$YES" ]; then
			say "DRY RUN: would restore the stock loader from $bak (sector 16 on: the partition table stays); --yes"
			return
		fi
		put_loader "$bak" $FIRST "$bak" || die "the stock loader did not take at sector 16: run this again"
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
