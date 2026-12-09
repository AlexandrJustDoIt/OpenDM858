#!/bin/sh
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
#
# emmc-install.sh: put OpenDM858 into the stock loader's recovery slot (p10) of the DM858.
#
# The stock U-Boot (env in p5) knows two boot paths:
#   boot_normal  = sunxi_flash read 40007800 boot;     boota 40007800   (p6, stock)
#   boot_recovery= sunxi_flash read 40007800 recovery; boota 40007800   (p10, ours)
# so the stock system, its calibration (p15) and its loader stay untouched: only the recovery
# slot is written, after being backed up. Boot selection: the recovery key at power-on
# (recovery_key_value 0x10..0x13 during bootdelay=2), the "boot-recovery" command in misc,
# or `adb reboot recovery`. A normal boot always gives the stock system back.
#
# Runs on the device (busybox sh): stock via `adb push ... /sdcard && adb shell`,
# our firmware via scp + ssh. Everything is a dry run until --yes.
#
#   emmc-install.sh show                     what is in p10 and misc now (read-only)
#   emmc-install.sh backup [DIR]             p10 -> DIR (default: the UDISK volume)
#   emmc-install.sh install boot.img [--yes] backup p10, then write the image to p10
#   emmc-install.sh restore BACKUP [--yes]   put an earlier p10 back
#   emmc-install.sh switch recovery|normal|--yes   set/clear the boot-recovery command in misc
#   emmc-install.sh default us|stock [--yes] the persistent flag: every power-on boots OpenDM858
#                                            (us) or the stock (stock). `us` sets the misc
#                                            boot-recovery command AND breaks the magic of the
#                                            stock boot image in p6 ("ANDROID!" -> "OPEN858!") so
#                                            the loader's normal path fails its check and falls
#                                            through to the recovery slot - the OOS switch trick;
#                                            `stock` undoes both. p6 itself is otherwise untouched
#                                            and the magic is the well-known "ANDROID!".
#   emmc-install.sh loader install IMG       our U-Boot into the eMMC boot partition (mmcblk0boot0):
#                                            the stock loader at user-area sector 16 stays untouched,
#                                            the BROM prefers boot0 - one command back (loader stock)
#   emmc-install.sh loader us|stock          boot from boot0 (our U-Boot) / user area (stock loader)
#   emmc-install.sh loader show              what the BROM boots now (EXT_CSD[179])
#
set -eu

# The stock toybox has the nodes under /dev/block; our own system's devtmpfs has them in
# /dev. Pick whichever exists so the script runs on both systems.
DEV=/dev/block/mmcblk0
[ -b ${DEV}p10 ] || DEV=/dev/mmcblk0
P6=${DEV}p6
P9=${DEV}p9
P10=${DEV}p10
P15=${DEV}p15
YES=""
[ "${2:-}" = "--yes" ] || [ "${3:-}" = "--yes" ] || [ "${4:-}" = "--yes" ] && YES=1

say() { echo "emmc-install: $*"; }
die() { echo "emmc-install: $*" >&2; exit 1; }

# the UDISK volume (p1, vfat) is where backups go on both systems
udisk() {
	for d in /data/media/sdcard /udisk /mnt/udisk; do
		[ -d "$d" ] && [ -w "$d" ] && { echo "$d"; return; }
	done
	mkdir -p /mnt/udisk 2>/dev/null || true
	mount -t vfat ${DEV}p1 /mnt/udisk 2>/dev/null || true
	[ -d /mnt/udisk ] && echo /mnt/udisk
}

need_root() { [ "$(id -u)" = 0 ] || die "run as root"; }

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
	case "$what" in
	us)
		if [ -z "$YES" ]; then
			say "DRY RUN: would set misc boot-recovery and change p6 magic $cur -> OPEN858!; --yes"
			return
		fi
		printf 'boot-recovery' | dd of=$P9 bs=512 seek=0 conv=notrunc 2>/dev/null
		printf 'boot-recovery' | dd of=$P9 bs=512 seek=32 conv=notrunc 2>/dev/null
		printf 'OPEN858!' | dd of=$P6 bs=512 seek=0 conv=notrunc 2>/dev/null
		sync
		# bring our falcon loader back too (it boots the recovery slot unconditionally,
		# so without it `default us` only works through the stock loader's misc path)
		ub=$(udisk)/u-boot-sunxi-with-spl.bin
		[ -f "$ub" ] || ub=/data/opendm858/u-boot-sunxi-with-spl.bin
		if [ -f "$ub" ]; then
			dd if="$ub" of=$DEV bs=1024 seek=8 conv=notrunc 2>/dev/null
			sync
			say "loader: our U-Boot at sector 16"
		fi
		say "default boot: OpenDM858 (misc=boot-recovery, p6 magic=$(dd if=$P6 bs=1 count=8 2>/dev/null))"
		;;
	stock)
		if [ -z "$YES" ]; then
			say "DRY RUN: would restore p6 magic ($cur -> ANDROID!) and clear misc; --yes"
			return
		fi
		printf 'ANDROID!' | dd of=$P6 bs=512 seek=0 conv=notrunc 2>/dev/null
		dd if=/dev/zero of=$P9 bs=512 seek=0 count=1 conv=notrunc 2>/dev/null
		dd if=/dev/zero of=$P9 bs=512 seek=32 count=1 conv=notrunc 2>/dev/null
		sync
		# our falcon loader boots the recovery slot unconditionally - `default stock` must
		# hand sector 16 back to the stock loader or the stock never boots
		bak=$(udisk)/dm858-stock-loader-latest.img
		[ -f "$bak" ] || bak=$(udisk)/opendm858-stock-loader.img
		[ -f "$bak" ] || bak=/data/opendm858/dm858-stock-loader-latest.img
		if [ -f "$bak" ]; then
			dd if="$bak" of=$DEV bs=1048576 count=4 conv=notrunc 2>/dev/null
			sync
			say "loader: stock loader restored (sector 16)"
		else
			say "warn: no $bak - run 'loader restore' with the stock loader backup"
		fi
		say "default boot: stock (p6 magic=$(dd if=$P6 bs=1 count=8 2>/dev/null), misc cleared)"
		;;
	*)	die "default wants us or stock" ;;
	esac
}

# The loader switch (c'): our U-Boot lives in the eMMC boot partition (mmcblk0boot0), the stock
# loader stays untouched at user-area sector 16 (8 KiB). mmc-bootcfg (in our initramfs) writes
# EXT_CSD[179] PARTITION_CONFIG: which source the BROM boots. Reversible in one command, the
# stock loader is never overwritten.
#   loader install IMG   write our u-boot-sunxi-with-spl.bin to mmcblk0boot0 and boot from it
#   loader us            boot from boot0 (our U-Boot)
#   loader stock         boot from the user area (the stock loader)
#   loader show          what the BROM will boot now
boot0_dev() {
	for d in "${DEV}boot0" /dev/block/mmcblk0boot0 /dev/mmcblk0boot0; do
		[ -b "$d" ] && { echo "$d"; return; }
	done
}

sig_of() { dd if="$1" bs=1 skip=4 count=8 2>/dev/null | tr -c '[:print:]' '.'; }

bootcfg() {
	[ -x /sbin/mmc-bootcfg ] || die "no /sbin/mmc-bootcfg (boot the OpenDM858 system)"
	/sbin/mmc-bootcfg "$@"
}

cmd_loader() {
	need_root
	what="${1:-}"
	case "$what" in
	show)
		say "user area sector 16 (this is what the R40 BROM boots): $(sector_dump $DEV 16 1 | dd bs=1 count=16 2>/dev/null | tr -c '[:print:]' '.')"
		[ -x /sbin/mmc-bootcfg ] && bootcfg show $DEV || true
		;;
	backup)
		dir="${2:-$(udisk)}"
		[ -d "$dir" ] || die "no backup directory"
		stamp=$(date +%Y%m%d-%H%M%S 2>/dev/null || echo now)
		out="$dir/dm858-stock-loader-$stamp.img"
		say "backing up the stock loader (first 4 MiB of the user area) to $out"
		dd if=$DEV of="$out" bs=1048576 count=4 2>/dev/null
		md5sum "$out"
		# also keep a copy on the device so "Boot Default -> Stock" / loader restore can find it
		mkdir -p /data/opendm858 2>/dev/null
		cp "$out" /data/opendm858/dm858-stock-loader-latest.img 2>/dev/null || true
		[ -f /data/opendm858/opendm858-stock-loader.img ] || cp "$out" /data/opendm858/opendm858-stock-loader.img 2>/dev/null || true
		say "keep this file: loader restore puts it back (also copied to /data/opendm858/)"
		;;
	install)
		img="${2:-}"
		[ -n "$img" ] || die "loader install needs u-boot-sunxi-with-spl.bin"
		[ -f "$img" ] || die "$img not found"
		[ "$(dd if="$img" bs=1 skip=4 count=8 2>/dev/null)" = "eGON.BT0" ] || die "$img is not a sunxi SPL image (no eGON.BT0)"
		bak=$(udisk)/dm858-stock-loader-latest.img
		if [ ! -f "$bak" ]; then
			dd if=$DEV of="$bak" bs=1048576 count=4 2>/dev/null
			say "stock loader backed up to $bak"
		fi
		if [ -z "$YES" ]; then
			say "DRY RUN: would write $img ($(wc -c < "$img") bytes) to $DEV sector 16 (bs=1k seek=8); --yes"
			return
		fi
		dd if="$img" of=$DEV bs=1024 seek=8 conv=notrunc 2>/dev/null
		sync
		cp "$img" /data/opendm858/u-boot-sunxi-with-spl.bin 2>/dev/null || true
		say "our U-Boot is at user area sector 16 (the R40 BROM boots it from there)"
		;;
	restore)
		bak="${2:-}"
		[ "$bak" = "--yes" ] && bak=""
		bak="${bak:-$(udisk)/dm858-stock-loader-latest.img}"
		[ -f "$bak" ] || bak="$(udisk)/opendm858-stock-loader.img"
		[ -f "$bak" ] || bak=/data/opendm858/dm858-stock-loader-latest.img
		[ -f "$bak" ] || die "no loader backup (loader restore FILE)"
		if [ -z "$YES" ]; then
			say "DRY RUN: would restore the stock loader from $bak; --yes"
			return
		fi
		dd if="$bak" of=$DEV bs=1048576 count=4 conv=notrunc 2>/dev/null
		sync
		say "stock loader restored from $bak"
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
*)	sed -n '3,30p' "$0" | sed 's/^# \{0,1\}//'; exit 1 ;;
esac
