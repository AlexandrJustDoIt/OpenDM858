#!/bin/sh
# Copyright (C) 2026 OpenDM858
# SPDX-License-Identifier: GPL-2.0-or-later
#
# test-boot-choice.sh: the boot choice of emmc-install.sh and the GEL install (gel/do_extract.sh) on
# files standing in for the DM858's eMMC - no device is touched. Each case builds a fake meter in a
# temporary folder (a 6 MiB "eMMC" with a partition table in sector 0 and the stock loader at
# sector 16, p6 with the stock boot image's magic, a cleared misc, a recovery slot), runs the
# script on it and compares the bytes. CI runs it; anyone can: sh kernel/sunxi/test-boot-choice.sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT INT TERM
n=0

fail() { echo "FAIL: $*" >&2; exit 1; }
ok() { n=$((n + 1)); echo "ok $n - $*"; }

# put BYTES (printf escapes) at OFFSET of FILE
put() { printf "$3" | dd of="$1" bs=1 seek="$2" conv=notrunc 2>/dev/null; }
# a loader's header at OFFSET of FILE: the stock boot0 (as the unit's sector 16 holds it), or ours
stock_at() { put "$1" "$2" '\314\000\000\352eGON.BT0'; put "$1" $(($2 + 20)) '0\000\000\000'; put "$1" $(($2 + 44)) '4.0'; }
ours_at() { put "$1" "$2" '\026\000\000\352eGON.BT0'; put "$1" $(($2 + 20)) 'SPL\002'; }
spl_at_16() { [ "$(dd if="$1" bs=1 skip=8212 count=3 2>/dev/null)" = SPL ]; }
magic() { dd if="$1" bs=1 count="${2:-8}" 2>/dev/null; }
head4() { dd if="$1" bs=1048576 count=4 2>/dev/null; }
same() { cmp -s "$1" "$2" || fail "$3: $1 differs from $2"; }

# a fake meter in DIR: mmcblk0 and its partitions, the meter's keep folder, the UDISK folder, and
# ours.bin, our falcon loader
meter() {
	m=$1
	mkdir -p "$m/keep" "$m/udisk"
	head -c 6291456 /dev/urandom > "$m/mmcblk0"
	put "$m/mmcblk0" 510 '\125\252'
	stock_at "$m/mmcblk0" 8192
	head -c 8192 /dev/urandom > "$m/mmcblk0p6"
	put "$m/mmcblk0p6" 0 'ANDROID!'
	head -c 32768 /dev/zero > "$m/mmcblk0p9"
	head -c 4194304 /dev/zero > "$m/mmcblk0p10"
	head -c 102400 /dev/urandom > "$m/ours.bin"
	ours_at "$m/ours.bin" 0
}
# as the GEL install of 0.0.1 and 0.0.2 left a meter: our loader at sector 16, the flags set
installed() {
	dd if="$1/ours.bin" of="$1/mmcblk0" bs=1024 seek=8 conv=notrunc 2>/dev/null
	put "$1/mmcblk0p6" 0 'OPEN858!'
	put "$1/mmcblk0p9" 0 'boot-recovery'
}
# copies of the three places a switch writes, under NAME; and the check that they are as they were
snap() { for f in mmcblk0 mmcblk0p6 mmcblk0p9; do cp "$1/$f" "$1/$f.$2"; done; }
unchanged() { for f in mmcblk0 mmcblk0p6 mmcblk0p9; do same "$1/$f" "$1/$f.$2" "$3"; done; }
# emmc-install.sh on the fake meter in DIR
emmc() {
	m=$1
	shift
	DM858_DEV="$m/mmcblk0" DM858_KEEP="$m/keep" DM858_UDISK="$m/udisk" sh "$here/emmc-install.sh" "$@"
}

# --- emmc-install.sh

m=$T/round-trip
meter "$m"
snap "$m" before
cp "$m/ours.bin" "$m/keep/u-boot-sunxi-with-spl.bin"
emmc "$m" default us --yes >/dev/null
head4 "$m/mmcblk0.before" > "$m/expect"
same "$m/keep/opendm858-stock-loader.img" "$m/expect" "the stock loader kept by default us"
spl_at_16 "$m/mmcblk0" || fail "default us: our loader is not at sector 16"
[ "$(magic "$m/mmcblk0p6")" = OPEN858! ] || fail "default us: p6 magic"
[ "$(magic "$m/mmcblk0p9" 13)" = boot-recovery ] || fail "default us: misc"
emmc "$m" default stock --yes >/dev/null
unchanged "$m" before "default us, then default stock"
ok "default us keeps the stock loader; default stock brings every byte back"

m=$T/gel-installed
meter "$m"
snap "$m" original
head4 "$m/mmcblk0" > "$m/stick-backup.img"
installed "$m"
snap "$m" installed
if emmc "$m" default stock --yes >/dev/null 2>&1; then fail "default stock went through without a backup"; fi
unchanged "$m" installed "a refused default stock"
ok "with our loader and no backup, default stock is refused and writes nothing"

# the stick's backup with another table in sector 0: written back from sector 16 on only
cp "$m/stick-backup.img" "$m/other-table.img"
put "$m/other-table.img" 0 'NOT-THIS-TABLE'
emmc "$m" loader restore "$m/other-table.img" --yes >/dev/null
dd if="$m/mmcblk0" of="$m/a" bs=512 count=16 2>/dev/null
dd if="$m/mmcblk0.installed" of="$m/b" bs=512 count=16 2>/dev/null
same "$m/a" "$m/b" "sectors 0-15 after loader restore"
dd if="$m/mmcblk0" of="$m/a" bs=512 skip=16 count=8176 2>/dev/null
dd if="$m/other-table.img" of="$m/b" bs=512 skip=16 count=8176 2>/dev/null
same "$m/a" "$m/b" "the loader area after loader restore"
emmc "$m" default stock --yes >/dev/null
unchanged "$m" original "loader restore, then default stock"
ok "loader restore writes from sector 16 on: the partition table stays; default stock then needs no backup"

m=$T/wrong-backup
meter "$m"
installed "$m"
head4 "$m/mmcblk0" > "$m/ours-backup.img"
head -c 1048576 /dev/zero > "$m/short.img"
snap "$m" installed
for f in ours-backup.img short.img; do
	if emmc "$m" loader restore "$m/$f" --yes >/dev/null 2>&1; then fail "loader restore took $f"; fi
done
unchanged "$m" installed "refused restores"
ok "a backup holding our loader, or too short, is refused"

m=$T/loader-install
meter "$m"
snap "$m" before
emmc "$m" loader install "$m/ours.bin" --yes >/dev/null
head4 "$m/mmcblk0.before" > "$m/expect"
same "$m/keep/opendm858-stock-loader.img" "$m/expect" "the stock loader kept by loader install"
same "$m/udisk/dm858-stock-loader-latest.img" "$m/expect" "the UDISK copy of loader install"
same "$m/keep/u-boot-sunxi-with-spl.bin" "$m/ours.bin" "our loader kept by loader install"
spl_at_16 "$m/mmcblk0" || fail "loader install: our loader is not at sector 16"
m=$T/loader-install-blocked
meter "$m"
mkdir -p "$m/keep/opendm858-stock-loader.new"
snap "$m" before
if emmc "$m" loader install "$m/ours.bin" --yes >/dev/null 2>&1; then fail "loader install went on without a copy of the stock loader"; fi
unchanged "$m" before "a loader install that could not keep the stock loader"
ok "loader install keeps the stock loader first, and stops when it cannot"

m=$T/flags-only
meter "$m"
snap "$m" before
put "$m/mmcblk0p6" 0 'OPEN858!'
put "$m/mmcblk0p9" 0 'boot-recovery'
emmc "$m" default stock --yes >/dev/null
unchanged "$m" before "default stock with the stock loader in place"
ok "with the stock loader in place, default stock needs no backup"

# --- the GEL install (gel/do_extract.sh)

# a fake meter as the stock updater hands it to the GEL: its files unpacked, a stick with the GEL
gmeter() {
	g=$1
	meter "$g"
	mkdir -p "$g/tmp/tools" "$g/media_rw/stick"
	cp "$g/ours.bin" "$g/tmp/tools/u-boot-sunxi-with-spl.bin"
	head -c 65536 /dev/urandom > "$g/tmp/tools/opendm858-boot.img"
	put "$g/tmp/tools/opendm858-boot.img" 0 'ANDROID!'
	: > "$g/media_rw/stick/OpenDM858Update.GEL"
}
gel() { DM858_TEST="$1" bash "$here/gel/do_extract.sh" >/dev/null 2>&1; }
p10_holds_the_image() {
	dd if="$1/mmcblk0p10" of="$1/a" bs=65536 count=1 2>/dev/null
	same "$1/a" "$1/tmp/tools/opendm858-boot.img" "the recovery slot"
}

g=$T/gel
gmeter "$g"
snap "$g" before
gel "$g" || fail "the GEL install failed: $(cat "$g/media_rw/stick/opendm858-install.log")"
head4 "$g/mmcblk0.before" > "$g/expect"
same "$g/data/opendm858/opendm858-stock-loader.img" "$g/expect" "GEL: the stock loader kept in the meter"
same "$g/media_rw/stick/opendm858-stock-loader.img" "$g/expect" "GEL: the stock loader on the stick"
same "$g/data/opendm858/u-boot-sunxi-with-spl.bin" "$g/ours.bin" "GEL: our loader kept in the meter"
spl_at_16 "$g/mmcblk0" || fail "GEL: our loader is not at sector 16"
[ "$(magic "$g/mmcblk0p6")" = OPEN858! ] || fail "GEL: p6 magic"
[ "$(magic "$g/mmcblk0p9" 13)" = boot-recovery ] || fail "GEL: misc"
p10_holds_the_image "$g"
DM858_DEV="$g/mmcblk0" DM858_KEEP="$g/data/opendm858" DM858_UDISK="$g/udisk" sh "$here/emmc-install.sh" default stock --yes >/dev/null
unchanged "$g" before "GEL install, then default stock from the kept copy"
ok "the GEL install keeps the stock loader in the meter and on the stick; it comes back from the meter's"

g=$T/gel-other-stick
gmeter "$g"
head -c 4194304 /dev/urandom > "$g/other.img"
stock_at "$g/other.img" 8192
cp "$g/other.img" "$g/media_rw/stick/opendm858-stock-loader.img"
snap "$g" before
gel "$g" || fail "the GEL install failed"
same "$g/media_rw/stick/opendm858-stock-loader.img" "$g/other.img" "GEL: another meter's backup on the stick"
set -- "$g"/media_rw/stick/opendm858-stock-loader-*.img
[ $# = 1 ] && [ -f "$1" ] || fail "GEL: this meter's backup was not put next to the other one"
head4 "$g/mmcblk0.before" > "$g/expect"
same "$1" "$g/expect" "GEL: this meter's backup next to the other one"
same "$g/data/opendm858/opendm858-stock-loader.img" "$g/expect" "GEL: the copy in the meter is this meter's"
ok "a stick with another meter's backup keeps it, and this meter's goes next to it"

g=$T/gel-no-stick
gmeter "$g"
rm "$g/media_rw/stick/OpenDM858Update.GEL"
snap "$g" before
gel "$g" || fail "the GEL install failed without a stick: $(cat "$g/tmp/opendm858-install.log")"
head4 "$g/mmcblk0.before" > "$g/expect"
same "$g/data/opendm858/opendm858-stock-loader.img" "$g/expect" "GEL without a stick: the stock loader kept in the meter"
spl_at_16 "$g/mmcblk0" || fail "GEL without a stick: our loader is not at sector 16"
ok "without a stick the stock loader is still kept, in the meter (it used to be kept nowhere)"

g=$T/gel-nowhere
gmeter "$g"
rm "$g/media_rw/stick/OpenDM858Update.GEL"
mkdir -p "$g/data"
: > "$g/data/opendm858"
gel "$g" || fail "the GEL install failed with nowhere to keep the loader"
spl_at_16 "$g/mmcblk0" && fail "GEL: our loader went in with no copy of the stock one kept"
[ "$(dd if="$g/mmcblk0" bs=1 skip=8196 count=8 2>/dev/null)" = eGON.BT0 ] || fail "GEL: the stock loader is gone"
p10_holds_the_image "$g"
[ "$(magic "$g/mmcblk0p9" 13)" = boot-recovery ] || fail "GEL: misc (the stock loader boots OpenDM858 by it)"
ok "with nowhere to keep a copy, the stock loader stays (and boots OpenDM858 by the flags)"

g=$T/gel-stock-default
gmeter "$g"
: > "$g/media_rw/stick/opendm858-stock-default.txt"
snap "$g" before
gel "$g" || fail "the GEL install failed with stock-default"
unchanged "$g" before "GEL with opendm858-stock-default.txt"
p10_holds_the_image "$g"
ok "opendm858-stock-default.txt keeps the stock loader and the flags"

g=$T/gel-wrong-loader
gmeter "$g"
cp "$g/mmcblk0" "$g/tmp/tools/u-boot-sunxi-with-spl.bin"
cp "$g/mmcblk0p10" "$g/p10.before"
snap "$g" before
if gel "$g"; then fail "the GEL install took a loader that is not ours"; fi
unchanged "$g" before "a GEL with the wrong loader"
same "$g/mmcblk0p10" "$g/p10.before" "the recovery slot after a refused GEL"
ok "a GEL whose loader is not ours writes nothing"

echo "all $n boot choice cases pass"
