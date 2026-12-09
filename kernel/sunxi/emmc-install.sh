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
#   emmc-install.sh install boot.img [--yes] backup p10, then write the image to p10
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
#                                            back from its backup when ours is there (refused
#                                            without one). The magic is the well-known "ANDROID!".
#   emmc-install.sh loader show              what sits at user-area sector 16, where the R40 boot
#                                            ROM loads the loader from: the stock loader or ours
#   emmc-install.sh loader backup [DIR]      the first 4 MiB of the user area (the loader) -> DIR
#   emmc-install.sh loader install IMG [--yes]  our falcon U-Boot to sector 16, after keeping a
#                                            copy of the stock loader in /data/opendm858
#   emmc-install.sh loader restore [FILE] [--yes]  the stock loader back: from the kept copy, or
#                                            FILE (opendm858-stock-loader.img from the install
#                                            stick). Only from sector 16 on: the partition table
#                                            in sectors 0 and 1 stays as it is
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
# loader without "SPL". A backup goes back only from sector 16 on: the partition table (the MBR in
# sector 0, the first extended record in sector 1) stays as it is, whatever the file holds there.
loader_kind() { # IMAGE [OFFSET of the loader in it, default sector 16]: ours, stock or none
	at=${2:-8192}
	dd if="$1" bs=1 skip=$((at + 4)) count=8 2>/dev/null | grep -q eGON.BT0 || { echo none; return; }
	dd if="$1" bs=1 skip=$((at + 20)) count=3 2>/dev/null | grep -q SPL && echo ours || echo stock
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
	blockdev --getsize64 "$1" 2>/dev/null && return
	echo $(( $(cat "/sys/class/block/$(basename "$1")/size" 2>/dev/null || echo 0) * 512 ))
}

sector_dump() { # offset-in-partition, count
	dd if="$1" bs=512 skip="$2" count="$3" 2>/dev/null
}

cmd_show() {
	need_root
	say "p6 (stock boot) first bytes:  $(sector_dump $P6 0 1 | dd bs=1 count=8 2>/dev/null | tr -c '[:print:]' '.')"
	say "p10 (recovery) first bytes:  $(sector_dump $P10 0 1 | dd bs=1 count=8 2>/dev/null | tr -c '[:print:]' '.')"
	say "p10 size: $(part_size $P10) bytes"
	say "misc command at 0:     $(sector_dump $P9 0 1 | dd bs=1 count=32 2>/dev/null | tr -c '[:print:]' '.')"
	say "misc command at 16KiB: $(sector_dump $P9 32 1 | dd bs=1 count=32 2>/dev/null | tr -c '[:print:]' '.')"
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
	[ -n "$img" ] || die "install needs the boot image"
	[ -f "$img" ] || die "no such image: $img"
	[ "$(dd if="$img" bs=1 count=8 2>/dev/null)" = "ANDROID!" ] || die "$img is not an Android boot image"
	psz=$(part_size $P10)
	isz=$(wc -c < "$img")
	[ "$isz" -le "$psz" ] || die "image $isz bytes does not fit p10 ($psz)"
	if [ -z "$YES" ]; then
		say "DRY RUN: would back up p10 and write $img ($isz bytes) to it"
		say "re-run with --yes to do it"
		return
	fi
	[ -n "$(udisk)" ] && cmd_backup "$(udisk)"
	say "writing $img to p10"
	dd if="$img" of=$P10 bs=1048576 2>/dev/null
	sync
	say "read back: $(sector_dump $P10 0 1 | dd bs=1 count=8 2>/dev/null | tr -c '[:print:]' '.')"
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
		printf 'boot-recovery' | dd of=$P9 bs=512 seek=0 conv=notrunc 2>/dev/null
		printf 'boot-recovery' | dd of=$P9 bs=512 seek=32 conv=notrunc 2>/dev/null
		printf 'OPEN858!' | dd of=$P6 bs=512 seek=0 conv=notrunc 2>/dev/null
		sync
		if [ -f "$ub" ]; then
			dd if="$ub" of=$DEV bs=1024 seek=8 conv=notrunc 2>/dev/null
			sync
			say "loader: our U-Boot at sector 16"
		fi
		say "default boot: OpenDM858 (misc=boot-recovery, p6 magic=$(dd if=$P6 bs=1 count=8 2>/dev/null))"
		;;
	stock)
		# our loader boots the recovery slot whatever the flags say: with it at sector 16 the
		# stock loader has to come back, from its backup - refused without one
		bak=""
		if [ "$now" = ours ]; then bak=$(find_stock_backup) || exit 1; fi
		if [ -z "$YES" ]; then
			say "DRY RUN: would $([ -n "$bak" ] && echo "restore the stock loader from $bak, ")restore p6 magic ($cur -> ANDROID!) and clear misc; --yes"
			return
		fi
		# the loader first: stopped half way, the stock loader boots OpenDM858 by the flags
		if [ -n "$bak" ]; then
			restore_loader "$bak"
			say "loader: stock loader restored from $bak (sector 16 on)"
		fi
		printf 'ANDROID!' | dd of=$P6 bs=512 seek=0 conv=notrunc 2>/dev/null
		dd if=/dev/zero of=$P9 bs=512 seek=0 count=1 conv=notrunc 2>/dev/null
		dd if=/dev/zero of=$P9 bs=512 seek=32 count=1 conv=notrunc 2>/dev/null
		sync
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
		say "user area sector 16 (what the R40 boot ROM starts): the $now loader ($(sector_dump $DEV 16 1 | dd bs=1 count=16 2>/dev/null | tr -c '[:print:]' '.'))"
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
		[ "$(loader_kind "$img" 0)" = ours ] || die "$img is not the OpenDM858 loader (a mainline U-Boot SPL)"
		if [ -z "$YES" ]; then
			say "DRY RUN: would keep a copy of the $now loader and write $img ($(wc -c < "$img" | tr -d ' ') bytes) to $DEV sector 16; --yes"
			return
		fi
		if [ "$now" = stock ]; then
			keep_stock_loader
			# under the name earlier versions of the System menu look for, too
			ud=$(udisk)
			[ -n "$ud" ] && cp "$KEEP/opendm858-stock-loader.img" "$ud/dm858-stock-loader-latest.img" 2>/dev/null || true
		fi
		dd if="$img" of=$DEV bs=1024 seek=8 conv=notrunc 2>/dev/null
		sync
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
install)  cmd_install "${2:-}" ;;
restore)  cmd_restore "${2:-}" ;;
switch)   cmd_switch "${2:-}" ;;
default)  cmd_default "${2:-}" ;;
loader)   cmd_loader "${2:-}" "${3:-}" ;;
*)	sed -n '3,/^set -eu/p' "$0" | grep '^#' | sed 's/^# \{0,1\}//'; exit 1 ;;
esac
