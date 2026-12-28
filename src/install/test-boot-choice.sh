#!/bin/sh
# Copyright (C) 2026 OpenDM858
# SPDX-License-Identifier: GPL-2.0-or-later
#
# test-boot-choice.sh: the boot choice and the installs of emmc-install.sh, and the GEL install (build-gel.py's file,
# run by its do_extract.sh), on files standing in for the DM858's eMMC - no device is touched. Each case builds a fake
# meter in a temporary folder (a 6 MiB "eMMC" with a partition table in sector 0 and the stock loader at sectors 16 and
# 256, p6 with the stock boot image's magic, a cleared misc, a recovery slot with an image), runs the script on it and
# compares the bytes. fuzz-installs.py cuts the power in all of them. CI runs it; anyone can:
# sh src/install/test-boot-choice.sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT INT TERM
n=0

fail() { echo "FAIL: $*" >&2; exit 1; }
ok() { n=$((n + 1)); echo "ok $n - $*"; }

# put BYTES (printf escapes) at OFFSET of FILE
put() { printf "$3" | dd of="$1" bs=1 seek="$2" conv=notrunc 2>/dev/null; }
# a loader's header at OFFSET of FILE, with the checksum the boot ROM checks over the length it gives:
# the stock boot0 (as the unit's sector 16 holds it, 32 KiB), or ours (an SPL of 24 KiB)
stock_at() { put "$1" "$2" '\314\000\000\352eGON.BT0'; put "$1" $(($2 + 20)) '0\000\000\000'; put "$1" $(($2 + 44)) '4.0'; seal "$1" "$2" 32768; }
ours_at() { put "$1" "$2" '\026\000\000\352eGON.BT0'; put "$1" $(($2 + 20)) 'SPL\002'; seal "$1" "$2" 24576; }
seal() { # FILE OFFSET LENGTH
	python3 - "$@" <<'EOF'
import struct, sys
f, at, n = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
with open(f, "r+b") as fd:
    fd.seek(at)
    b = bytearray(fd.read(n))
    struct.pack_into("<II", b, 12, 0x5F0A6C39, n)
    struct.pack_into("<I", b, 12, sum(struct.unpack_from("<%dI" % (n // 4), b)) & 0xFFFFFFFF)
    fd.seek(at)
    fd.write(b)
EOF
}
# a loader whose write stopped half way: its header, but a sector of its SPL from something else
tear() { dd if=/dev/urandom of="$1" bs=512 seek=$(($2 / 512 + 20)) count=1 conv=notrunc 2>/dev/null; }
magic() { dd if="$1" bs=1 count="${2:-8}" 2>/dev/null | tr -d '\000'; }
head4() { dd if="$1" bs=1048576 count=4 2>/dev/null; }
same() { cmp -s "$1" "$2" || fail "$3: $1 differs from $2"; }
# the user area of DIR: the stock's, with the 32 KiB that a loader takes at sector 16 from FILE
at16() { # DIR FILE TEXT
	cp "$1/mmcblk0.stock" "$1/a"
	dd if="$2" of="$1/a" bs=1024 seek=8 count=32 conv=notrunc 2>/dev/null
	same "$1/a" "$1/mmcblk0" "$3: the user area"
}

# a boot image in FILE with our layout: zImage at 0x42000000, DTB at 0x43000000, the initramfs at
# RAMDISK (0x43400000)
image() {
	head -c 65536 /dev/urandom > "$1"
	python3 - "$1" "${2:-0x43400000}" <<'EOF'
import struct, sys
with open(sys.argv[1], "r+b") as f:
    f.write(b"ANDROID!" + struct.pack("<8I", 0x8000, 0x42000000, 0x6000, int(sys.argv[2], 16), 0x800, 0x43000000, 0, 2048))
EOF
}

# a fake meter in DIR: mmcblk0 and its partitions, the meter's keep folder, the UDISK folder, and
# ours.bin, our falcon loader (its file reaches past the spare place at sector 256)
meter() {
	m=$1
	mkdir -p "$m/keep" "$m/udisk"
	head -c 6291456 /dev/urandom > "$m/mmcblk0"
	put "$m/mmcblk0" 510 '\125\252'
	stock_at "$m/mmcblk0" 8192
	dd if="$m/mmcblk0" bs=1024 skip=8 count=32 2>/dev/null | dd of="$m/mmcblk0" bs=1024 seek=128 conv=notrunc 2>/dev/null
	head -c 8192 /dev/urandom > "$m/mmcblk0p6"
	put "$m/mmcblk0p6" 0 'ANDROID!'
	head -c 32768 /dev/zero > "$m/mmcblk0p9"
	image "$m/mmcblk0p10"
	dd if=/dev/zero of="$m/mmcblk0p10" bs=65536 seek=1 count=63 conv=notrunc 2>/dev/null
	head -c 204800 /dev/urandom > "$m/ours.bin"
	ours_at "$m/ours.bin" 0
	cp "$m/mmcblk0" "$m/mmcblk0.stock"
}
# an installed meter with everything an install may have to clean up: the whole file of our loader from
# sector 16 on, over the spare place, p6 without its magic, the command in misc and a second one at 16 KiB,
# which the stock loader does not read; a copy of both loaders in the meter
installed() {
	dd if="$1/ours.bin" of="$1/mmcblk0" bs=1024 seek=8 conv=notrunc 2>/dev/null
	cp "$1/ours.bin" "$1/keep/u-boot-sunxi-with-spl.bin"
	head4 "$1/mmcblk0.stock" > "$1/keep/opendm858-stock-loader.img"
	spoil "$1"
	put "$1/mmcblk0p9" 0 'boot-recovery'
	put "$1/mmcblk0p9" 16384 'boot-recovery'
}
# p6 without the magic of the stock boot image: the stock loader does not start it
spoil() { put "$1/mmcblk0p6" 0 'OPEN858!'; }
# whether misc has the command at OFFSET, with the zero that ends it: the stock loader compares it whole
command_at() { [ "$(dd if="$1/mmcblk0p9" bs=1 skip="$2" count=14 2>/dev/null | tr '\000' .)" = boot-recovery. ] && echo on || echo off; }
# misc with the command (on) or without it (off), no second one, and p6 with its magic
command_is() { # DIR on|off TEXT
	[ "$(magic "$1/mmcblk0p6") $(command_at "$1" 0) $(command_at "$1" 16384)" = "ANDROID! $2 off" ] \
		|| fail "$3: the command in misc is not $2, or p6 is without its magic"
}
# copies of the user area, p6 and misc under NAME; and the check that they are as they were, or p6 and misc alone
snap() { for f in mmcblk0 mmcblk0p6 mmcblk0p9; do cp "$1/$f" "$1/$f.$2"; done; }
unchanged() { same "$1/mmcblk0" "$1/mmcblk0.$2" "$3"; p6_and_misc_unchanged "$@"; }
p6_and_misc_unchanged() { for f in mmcblk0p6 mmcblk0p9; do same "$1/$f" "$1/$f.$2" "$3"; done; }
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
at16 "$m" "$m/ours.bin" "default us"
p6_and_misc_unchanged "$m" before "default us"
emmc "$m" default stock --yes >/dev/null
unchanged "$m" before "default us, then default stock"
ok "default us keeps the stock loader and writes sector 16's place alone; default stock brings every byte back"

emmc "$m" default us --yes >/dev/null
rm "$m/keep/opendm858-stock-loader.img"
emmc "$m" default stock --yes >/dev/null
unchanged "$m" before "default stock without the kept copy"
ok "without the kept copy, default stock takes the stock loader from its spare place on the eMMC"

m=$T/default-us-empty-slot
meter "$m"
cp "$m/ours.bin" "$m/keep/u-boot-sunxi-with-spl.bin"
dd if=/dev/zero of="$m/mmcblk0p10" bs=512 count=1 conv=notrunc 2>/dev/null
snap "$m" before
for c in "default us" "switch recovery" "loader install $m/ours.bin"; do
	if emmc "$m" $c --yes >/dev/null 2>&1; then fail "$c went through with nothing to start in the slot"; fi
done
unchanged "$m" before "a boot choice with nothing to start"
ok "with no image in the slot, nothing makes the meter start it"

m=$T/gel-installed
meter "$m"
snap "$m" original
head4 "$m/mmcblk0" > "$m/stick-backup.img"
installed "$m"
rm "$m/keep/opendm858-stock-loader.img"
snap "$m" installed
image "$m/next.img"
for c in "default stock" "install $m/next.img"; do
	if emmc "$m" $c --yes >"$m/log" 2>&1; then fail "$c went through without a backup"; fi
	grep -q "no stock loader backup in the meter" "$m/log" || fail "$c without a backup said: $(cat "$m/log")"
done
unchanged "$m" installed "a refused default stock and install"
ok "with our loader and no stock loader anywhere, default stock and install are refused and write nothing"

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
rm "$m/keep/opendm858-stock-loader.img"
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
same "$m/keep/u-boot-sunxi-with-spl.bin" "$m/ours.bin" "our loader kept by loader install"
at16 "$m" "$m/ours.bin" "loader install"
p6_and_misc_unchanged "$m" before "loader install"
m=$T/loader-install-blocked
meter "$m"
mkdir -p "$m/keep/opendm858-stock-loader.img.new"
snap "$m" before
if emmc "$m" loader install "$m/ours.bin" --yes >/dev/null 2>&1; then fail "loader install went on without a copy of the stock loader"; fi
unchanged "$m" before "a loader install that could not keep the stock loader"
ok "loader install keeps the stock loader first, and stops when it cannot"

m=$T/by-command
meter "$m"
snap "$m" before
spoil "$m"
put "$m/mmcblk0p9" 0 'boot-recovery'
emmc "$m" default stock --yes >/dev/null
unchanged "$m" before "default stock with the stock loader in place"
ok "with the stock loader in place, default stock needs no backup"
emmc "$m" switch recovery --yes >/dev/null
command_is "$m" on "switch recovery"
same "$m/mmcblk0" "$m/mmcblk0.before" "switch recovery: the user area"
same "$m/mmcblk0p6" "$m/mmcblk0p6.before" "switch recovery: p6"
emmc "$m" switch normal --yes >/dev/null
unchanged "$m" before "switch recovery, then switch normal"
ok "switch writes the command in misc and nothing else"
emmc "$m" default us --yes >/dev/null
command_is "$m" on "default us without a copy of our loader"
same "$m/mmcblk0" "$m/mmcblk0.before" "default us without a copy of our loader: the user area"
cp "$m/ours.bin" "$m/keep/u-boot-sunxi-with-spl.bin"
emmc "$m" default us --yes >/dev/null
at16 "$m" "$m/ours.bin" "default us with it"
p6_and_misc_unchanged "$m" before "default us with it"
ok "without a copy of our loader, default us goes by the command, which goes once our loader is in"

m=$T/misc-ff
meter "$m"
head -c 32768 /dev/zero | tr '\000' '\377' > "$m/mmcblk0p9"
snap "$m" before
emmc "$m" switch normal --yes >/dev/null
unchanged "$m" before "switch normal without a command in misc"
emmc "$m" switch recovery --yes >/dev/null
command_is "$m" on "switch recovery on a misc full of 0xff"
ok "the command in misc ends with its zero, whatever was there; without one misc is not written"

m=$T/no-stock-image
meter "$m"
installed "$m"
put "$m/mmcblk0p6" 0 'SOMETHNG'
cp "$m/mmcblk0p10" "$m/p10.before"
image "$m/next.img"
snap "$m" before
for c in "default stock" "switch normal" "install $m/next.img"; do
	if emmc "$m" $c --yes >"$m/log" 2>&1; then fail "$c went through without the stock boot image"; fi
	grep -q "holds no stock boot image: nothing written" "$m/log" || fail "$c without it said: $(cat "$m/log")"
done
unchanged "$m" before "a boot choice without the stock boot image"
same "$m/mmcblk0p10" "$m/p10.before" "the recovery slot without the stock boot image"
ok "with no boot image in p6, nothing makes the meter start the stock"

m=$T/show
meter "$m"
shows() { # WHAT LOADER
	emmc "$m" show > "$m/log"
	grep -q "the meter starts $1\$" "$m/log" && grep -q "loader at sector 16: $2\$" "$m/log" || fail "show said: $(cat "$m/log")"
}
shows 'the stock (p6)' stock
emmc "$m" switch recovery --yes >/dev/null
shows p10 stock
installed "$m"
shows p10 ours
grep -q 'p6 (stock boot) first bytes:  OPEN858!' "$m/log" && grep -q 'p9 (misc) first bytes:  boot-recovery' "$m/log" \
	|| fail "show did not print the magics: $(cat "$m/log")"
emmc "$m" loader show | grep -q 'the ours loader (\.\.\.\.eGON\.BT0' || fail "loader show did not print the loader's header"
ok "show says what the meter starts, and like loader show what is where"

# --- emmc-install.sh install: the image, after the loader beside it

# a release in DIR/rel: an image and a loader of ours that is not the one ours.bin installed
release() {
	mkdir -p "$1/rel"
	image "$1/rel/opendm858-boot.img"
	head -c 204800 /dev/urandom > "$1/rel/u-boot-sunxi-with-spl.bin"
	ours_at "$1/rel/u-boot-sunxi-with-spl.bin" 0
}
p10_is() { dd if="$1/mmcblk0p10" of="$1/a" bs=65536 count=1 2>/dev/null; same "$1/a" "$2" "$3"; }

m=$T/install-update
meter "$m"
installed "$m"
release "$m"
: > "$m/keep/opendm858-p10-backup.img"
: > "$m/keep/opendm858-loader-before-update.bin"
emmc "$m" install "$m/rel/opendm858-boot.img" --yes >/dev/null
at16 "$m" "$m/rel/u-boot-sunxi-with-spl.bin" "install"
same "$m/keep/u-boot-sunxi-with-spl.bin" "$m/rel/u-boot-sunxi-with-spl.bin" "install: the kept copy of our loader"
p10_is "$m" "$m/rel/opendm858-boot.img" "install: the recovery slot"
command_is "$m" off "install"
[ "$(ls "$m/keep")" = "opendm858-stock-loader.img
u-boot-sunxi-with-spl.bin" ] || fail "install: the meter keeps $(ls "$m/keep")"
ok "install puts in the image, and the loader beside it where ours is; the spare place holds the stock's again"

m=$T/install-named-loader
meter "$m"
installed "$m"
release "$m"
mv "$m/rel/u-boot-sunxi-with-spl.bin" "$m/named.bin"
emmc "$m" install "$m/rel/opendm858-boot.img" "$m/named.bin" --yes >/dev/null
at16 "$m" "$m/named.bin" "install IMAGE LOADER"
p10_is "$m" "$m/rel/opendm858-boot.img" "install IMAGE LOADER: the recovery slot"
ok "install IMAGE LOADER takes the loader named"

m=$T/install-stock
meter "$m"
release "$m"
snap "$m" before
emmc "$m" install "$m/rel/opendm858-boot.img" --yes >/dev/null
unchanged "$m" before "install with the stock loader at sector 16"
same "$m/keep/u-boot-sunxi-with-spl.bin" "$m/rel/u-boot-sunxi-with-spl.bin" "install over the stock loader: the kept copy"
p10_is "$m" "$m/rel/opendm858-boot.img" "install over the stock loader: the recovery slot"
emmc "$m" switch recovery --yes >/dev/null
snap "$m" before
image "$m/rel/opendm858-boot.img"
emmc "$m" install "$m/rel/opendm858-boot.img" --yes >/dev/null
unchanged "$m" before "install where the stock loader starts the slot"
p10_is "$m" "$m/rel/opendm858-boot.img" "install where the stock loader starts the slot: the slot"
ok "with the stock loader at sector 16, install leaves it and what it starts, and keeps the release's loader"

m=$T/install-wrong-loader
meter "$m"
installed "$m"
release "$m"
stock_at "$m/rel/u-boot-sunxi-with-spl.bin" 0
cp "$m/mmcblk0p10" "$m/p10.before"
snap "$m" before
if emmc "$m" install "$m/rel/opendm858-boot.img" --yes >/dev/null 2>&1; then fail "install took a loader that is not ours"; fi
unchanged "$m" before "install with a loader that is not ours"
same "$m/mmcblk0p10" "$m/p10.before" "the recovery slot after a refused install"
same "$m/keep/u-boot-sunxi-with-spl.bin" "$m/ours.bin" "a refused install: the kept loader"
ok "a loader beside the image that is not ours: install writes nothing"

m=$T/install-dry
meter "$m"
installed "$m"
release "$m"
cp "$m/mmcblk0p10" "$m/p10.before"
snap "$m" before
emmc "$m" install "$m/rel/opendm858-boot.img" >/dev/null
unchanged "$m" before "install without --yes"
same "$m/mmcblk0p10" "$m/p10.before" "the recovery slot after a dry run"
same "$m/keep/u-boot-sunxi-with-spl.bin" "$m/ours.bin" "a dry run: the kept loader"
ok "install without --yes writes nothing"

# writes that do not take: the eMMC refuses them (a read-only file; root writes anyway)
if [ "$(id -u)" != 0 ]; then
	m=$T/install-loader-fails
	meter "$m"
	installed "$m"
	release "$m"
	cp "$m/mmcblk0p10" "$m/p10.before"
	snap "$m" before
	chmod a-w "$m/mmcblk0"
	if emmc "$m" install "$m/rel/opendm858-boot.img" --yes >"$m/log" 2>&1; then fail "install went on after the loader did not take"; fi
	chmod u+w "$m/mmcblk0"
	grep -q "the stock loader did not take: nothing installed" "$m/log" || fail "install with a failing loader write said: $(cat "$m/log")"
	same "$m/mmcblk0" "$m/mmcblk0.before" "the user area after a loader write that did not take"
	same "$m/mmcblk0p10" "$m/p10.before" "the recovery slot after a loader write that did not take"
	emmc "$m" install "$m/rel/opendm858-boot.img" --yes >/dev/null
	at16 "$m" "$m/rel/u-boot-sunxi-with-spl.bin" "install again"
	command_is "$m" off "install again"
	ok "a stock loader that does not take stops the install before the image; again, it goes through"

	m=$T/install-image-fails
	meter "$m"
	installed "$m"
	release "$m"
	cp "$m/mmcblk0p10" "$m/p10.before"
	chmod a-w "$m/mmcblk0p10"
	if emmc "$m" install "$m/rel/opendm858-boot.img" --yes >"$m/log" 2>&1; then fail "install said done with a recovery slot that did not take the image"; fi
	chmod u+w "$m/mmcblk0p10"
	grep -q "did not take: the meter starts the stock until an install does" "$m/log" || fail "a failed image write said: $(cat "$m/log")"
	same "$m/mmcblk0" "$m/mmcblk0.stock" "the stock loader in both places after an image that did not take"
	command_is "$m" off "an image that did not take"
	ok "an image the slot does not take leaves the stock standing in"
fi

m=$T/restore
meter "$m"
installed "$m"
cp "$m/mmcblk0p10" "$m/p10.before"
emmc "$m" backup "$m/udisk" >/dev/null
release "$m"
emmc "$m" install "$m/rel/opendm858-boot.img" --yes >/dev/null
emmc "$m" restore "$m"/udisk/dm858-p10-recovery-*.img --yes >/dev/null
same "$m/mmcblk0p10" "$m/p10.before" "restore: the recovery slot"
at16 "$m" "$m/rel/u-boot-sunxi-with-spl.bin" "restore keeps the loader"
command_is "$m" off "restore"
# the stock's own recovery image, which our loader does not boot
head -c 65536 /dev/urandom > "$m/stock-recovery.img"
put "$m/stock-recovery.img" 0 'ANDROID!'
if emmc "$m" restore "$m/stock-recovery.img" --yes >/dev/null 2>&1; then fail "restore put in an image that the meter cannot start"; fi
same "$m/mmcblk0p10" "$m/p10.before" "a refused restore: the recovery slot"
emmc "$m" default stock --yes >/dev/null
emmc "$m" restore "$m/stock-recovery.img" --yes >/dev/null
p10_is "$m" "$m/stock-recovery.img" "restore with the stock as the default"
ok "restore puts an earlier slot back; the stock's own only where the meter starts the stock"

m=$T/backup
meter "$m"
emmc "$m" backup >/dev/null
same "$(echo "$m"/keep/dm858-p10-recovery-*.img)" "$m/mmcblk0p10" "backup without a folder named"
emmc "$m" loader backup "$m/udisk" >/dev/null
head4 "$m/mmcblk0" > "$m/expect"
same "$(echo "$m"/udisk/dm858-stock-loader-*.img)" "$m/expect" "loader backup"
installed "$m"
mkdir "$m/full"
# (nowhere to write, no room for a file of 4 MiB, and no stock loader to back up)
for c in "backup $m/nowhere" "backup $m/full" "loader backup $m/full"; do
	if (trap '' XFSZ; ulimit -f 2048; emmc "$m" $c >"$m/log" 2>&1); then fail "$c said nothing"; fi
	grep -q "no backup" "$m/log" || fail "$c said: $(cat "$m/log")"
done
[ -z "$(ls "$m/full")" ] || fail "a backup that did not take left $(ls "$m/full")"
ok "backup and loader backup read back what they wrote, or say that there is no backup"

# --- loaders the boot ROM would refuse, and images the loader at sector 16 would not boot

m=$T/install-torn-loader
meter "$m"
installed "$m"
release "$m"
tear "$m/mmcblk0" 8192
[ "$(DM858_DEV="$m/mmcblk0" sh "$here/emmc-install.sh" loader show | grep -c broken)" = 1 ] || fail "loader show: a torn loader is not called broken"
emmc "$m" install "$m/rel/opendm858-boot.img" --yes >/dev/null
at16 "$m" "$m/rel/u-boot-sunxi-with-spl.bin" "install over a torn loader"
ok "install mends a loader at sector 16 that the boot ROM would refuse"

m=$T/default-stock-torn
meter "$m"
snap "$m" original
head4 "$m/mmcblk0" > "$m/keep/opendm858-stock-loader.img"
installed "$m"
tear "$m/mmcblk0" 8192
emmc "$m" default stock --yes >/dev/null
unchanged "$m" original "default stock over a torn loader"
ok "default stock brings the stock loader back over a torn one too"

m=$T/install-damaged-loader
meter "$m"
installed "$m"
release "$m"
tear "$m/rel/u-boot-sunxi-with-spl.bin" 0
cp "$m/mmcblk0p10" "$m/p10.before"
snap "$m" before
if emmc "$m" install "$m/rel/opendm858-boot.img" --yes >/dev/null 2>&1; then fail "install took a damaged loader"; fi
if emmc "$m" loader install "$m/rel/u-boot-sunxi-with-spl.bin" --yes >/dev/null 2>&1; then fail "loader install took a damaged loader"; fi
unchanged "$m" before "a damaged loader"
same "$m/mmcblk0p10" "$m/p10.before" "the recovery slot with a damaged loader"
ok "a damaged loader file is refused, and nothing is written"

m=$T/install-bounds
meter "$m"
installed "$m"
release "$m"
rm "$m/rel/u-boot-sunxi-with-spl.bin"
image "$m/rel/opendm858-boot.img" 0x4a400000
cp "$m/mmcblk0p10" "$m/p10.before"
if emmc "$m" install "$m/rel/opendm858-boot.img" --yes >"$m/log" 2>&1; then fail "install took an image the loader at sector 16 does not boot"; fi
grep -q "does not boot" "$m/log" || fail "an image out of bounds said: $(cat "$m/log")"
same "$m/mmcblk0p10" "$m/p10.before" "the recovery slot after an image out of bounds"
image "$m/rel/opendm858-boot.img"
emmc "$m" install "$m/rel/opendm858-boot.img" --yes >/dev/null
p10_is "$m" "$m/rel/opendm858-boot.img" "an image without its loader, inside the bounds"
ok "without its loader, an image goes in only if the loader at sector 16 boots it"

# --- the GEL install (do_extract.sh)

# what the stock's updater runs beside it: the text on its screen - a property holds 91 characters, a longer text is
# not set -, and the path of the file it unpacked, in the cases that have one
mkdir "$T/bin"
printf '%s\n' '#!/bin/sh' '[ ${#2} -gt 91 ] || echo "$2" > "$DM858_TEST/screen"' > "$T/bin/setprop"
printf '%s\n' '#!/bin/sh' 'cat "$DM858_TEST/gel_path" 2>/dev/null' > "$T/bin/getprop"
chmod +x "$T/bin/setprop" "$T/bin/getprop"
# a fake meter as that updater hands it to the GEL: its files unpacked, a stick with the GEL; the stock's recovery image
# in the slot, whose kernel goes to 0x40008000, and factory data
gmeter() {
	g=$1
	meter "$g"
	put "$g/mmcblk0p10" 12 '\000\200\000\100'
	cp "$g/mmcblk0p10" "$g/p10.stock"
	mkdir -p "$g/tmp" "$g/media_rw/stick" "$g/rigol/data/a folder"
	head -c 3000 /dev/urandom > "$g/rigol/data/cali_10_0.cal"
	echo "of this meter: $g" > "$g/rigol/data/a folder/mac.conf"
	image "$g/opendm858-boot.img"
	python3 "$here/build-gel.py" "$g/opendm858-boot.img" --loader "$g/ours.bin" \
		--out "$g/media_rw/stick/OpenDM858Update.GEL" >/dev/null
	tar -xzf "$g/media_rw/stick/OpenDM858Update.GEL" -C "$g/tmp"
}
# (with `room` set it can write no larger file, in blocks of 512 bytes: a stick that is nearly full)
room=
gel() (
	[ -z "$room" ] || { trap '' XFSZ; ulimit -f "$room"; }
	DM858_TEST="$1" PATH="$T/bin:$PATH" bash "$1/tmp/shell/do_extract.sh" >/dev/null 2>&1
)
gel_emmc() { g=$1; shift; DM858_DEV="$g/mmcblk0" DM858_KEEP="$g/data/opendm858" DM858_UDISK="$g/udisk" sh "$here/emmc-install.sh" "$@"; }
p10_holds_the_image() {
	dd if="$1/mmcblk0p10" of="$1/a" bs=65536 count=1 2>/dev/null
	same "$1/a" "$1/tmp/tools/opendm858-boot.img" "the recovery slot"
}
screen_is() { [ "$(cat "$1/screen")" = "$2" ] || fail "$3: the stock's screen says $(cat "$1/screen")"; }
no_backup="err:No backup, so nothing installed: free 40 MB on the USB stick, or take another one"
# a GEL install that stops before it writes: it says why on the stock's screen, and the meter is as it was
gel_stops() { # DIR TEXT [SCREEN]
	snap "$1" before
	cp "$1/mmcblk0p10" "$1/p10.before"
	if gel "$1"; then fail "$2: the GEL install went on"; fi
	unchanged "$1" before "$2"
	same "$1/mmcblk0p10" "$1/p10.before" "$2: the recovery slot"
	[ ! -e "$1/data" ] || fail "$2: something was written to the meter's /data"
	screen_is "$1" "${3:-$no_backup}" "$2"
}
backups() { ls "$1" | sed -n 's/^opendm858-\(.*\)/\1/p' | tr '\n' ' '; }

g=$T/gel
gmeter "$g"
snap "$g" before
gel "$g" || fail "the GEL install failed: $(cat "$g/media_rw/stick/opendm858-install.log")"
head4 "$g/mmcblk0.before" > "$g/expect"
same "$g/data/opendm858/opendm858-stock-loader.img" "$g/expect" "GEL: the stock loader kept in the meter"
same "$g/media_rw/stick/opendm858-stock-loader.img" "$g/expect" "GEL: the stock loader on the stick"
same "$g/data/opendm858/u-boot-sunxi-with-spl.bin" "$g/ours.bin" "GEL: our loader kept in the meter"
at16 "$g" "$g/ours.bin" "GEL"
p6_and_misc_unchanged "$g" before "GEL"
p10_holds_the_image "$g"
screen_is "$g" 100 "GEL"
same "$g/media_rw/stick/opendm858-p10-stock-recovery.img" "$g/p10.stock" "GEL: the stock's recovery slot on the stick"
diff -r "$g/rigol/data" "$g/media_rw/stick/opendm858-rigol-data-backup" || fail "GEL: the factory data on the stick"
gel_emmc "$g" default stock --yes >/dev/null
unchanged "$g" before "GEL install, then default stock from the kept copy"
ok "the GEL install writes the slot and sector 16's place, and keeps the stock loader, in the meter and on the stick"

have="install.log p10-stock-recovery.img rigol-data-backup stock-loader.img "
[ "$(backups "$g/media_rw/stick")" = "$have" ] || fail "GEL: on the stick are $(backups "$g/media_rw/stick")"
gel "$g" || fail "the second GEL install failed"
[ "$(backups "$g/media_rw/stick")" = "$have" ] || fail "the second GEL install left $(backups "$g/media_rw/stick")"
same "$g/media_rw/stick/opendm858-p10-stock-recovery.img" "$g/p10.stock" "the stock's recovery slot after a second install"
ok "a second install of the same meter copies nothing again, and OpenDM858's image is no backup of the stock's"

g=$T/gel-other-stick
gmeter "$g"
stick=$g/media_rw/stick
head -c 4194304 /dev/urandom > "$g/other.img"
stock_at "$g/other.img" 8192
cp "$g/other.img" "$stick/opendm858-stock-loader.img"
cp "$g/mmcblk0p10" "$stick/opendm858-p10-stock-recovery.img"
mkdir "$stick/opendm858-rigol-data-backup"
echo "of another meter" > "$stick/opendm858-rigol-data-backup/mac.conf"
snap "$g" before
gel "$g" || fail "the GEL install failed"
same "$stick/opendm858-stock-loader.img" "$g/other.img" "GEL: another meter's backup on the stick"
[ "$(cat "$stick"/opendm858-rigol-data-backup/*)" = "of another meter" ] || fail "GEL: another meter's factory data changed"
set -- "$stick"/opendm858-stock-loader-*.img "$stick"/opendm858-rigol-data-backup-* "$stick"/opendm858-p10-*
[ $# = 3 ] && [ -f "$1" ] && [ -d "$2" ] || fail "GEL: this meter's backups were not put next to the other's: $*"
head4 "$g/mmcblk0.before" > "$g/expect"
same "$1" "$g/expect" "GEL: this meter's backup next to the other one"
diff -r "$g/rigol/data" "$2" || fail "GEL: this meter's factory data next to the other's"
same "$g/data/opendm858/opendm858-stock-loader.img" "$g/expect" "GEL: the copy in the meter is this meter's"
ok "a stick with another meter's backups keeps them, and this meter's go next to them; what both share is there once"

g=$T/gel-elsewhere
gmeter "$g"
mkdir -p "$g/UserData/a folder"
mv "$g/media_rw/stick/OpenDM858Update.GEL" "$g/UserData/a folder/x.GEL"
: > "$g/media_rw/stick/another.GEL"
: > "$g/UserData/a folder/opendm858-no-loader.txt"
echo "$g/UserData/a folder/x.GEL" > "$g/gel_path"
gel "$g" || fail "the GEL install failed from a folder: $(cat "$g/UserData/a folder/opendm858-install.log")"
[ "$(backups "$g/UserData/a folder")" = "install.log no-loader.txt p10-stock-recovery.img rigol-data-backup stock-loader.img " ] \
	|| fail "next to an update file in a folder are $(backups "$g/UserData/a folder")"
[ -z "$(backups "$g/media_rw/stick")" ] || fail "a stick whose update file was not picked got $(backups "$g/media_rw/stick")"
command_is "$g" on "GEL from a folder with opendm858-no-loader.txt"
ok "the folder of the update file that was picked takes the backups, and its opendm858-no-loader.txt counts"

g=$T/gel-no-stick
gmeter "$g"
rm "$g/media_rw/stick/OpenDM858Update.GEL"
gel_stops "$g" "a GEL install that finds no place for the backups"
ok "with no place for the backups nothing is installed, and the stock's screen says why"

# a stick with room for 1 MiB files at most, and each of the three backups in turn the first that is larger
for first in p10-stock-recovery.img rigol-data-backup stock-loader.img; do
	g=$T/gel-full-$first
	gmeter "$g"
	[ $first = p10-stock-recovery.img ] || image "$g/mmcblk0p10"
	[ $first != rigol-data-backup ] || head -c 3000000 /dev/urandom > "$g/rigol/data/large.cal"
	room=2048
	gel_stops "$g" "a stick too full for $first"
	room=
	case " $(backups "$g/media_rw/stick")" in
	*" $first "*|*" backup.new "*) fail "a stick too full for $first kept a part of it: $(backups "$g/media_rw/stick")" ;;
	esac
	grep -q "opendm858-$first did not take" "$g/media_rw/stick/opendm858-install.log" || fail "a full stick: the log does not say so"
done
ok "a stick that takes one of the three backups only in part stops the install before it writes, and keeps no part"

if [ "$(id -u)" != 0 ]; then
	g=$T/gel-locked-stick
	gmeter "$g"
	chmod a-w "$g/media_rw/stick"
	gel_stops "$g" "a stick that cannot be written"
	chmod u+w "$g/media_rw/stick"
	ok "a stick that cannot be written stops the install too"
fi

g=$T/gel-nowhere
gmeter "$g"
mkdir -p "$g/data"
: > "$g/data/opendm858"
gel "$g" || fail "the GEL install failed with nowhere to keep the loader"
same "$g/mmcblk0" "$g/mmcblk0.stock" "GEL: the stock loader with no copy of it kept"
p10_holds_the_image "$g"
command_is "$g" on "GEL with nowhere to keep a copy"
ok "with nowhere in the meter to keep a copy, the stock loader stays, and starts OpenDM858 by the command in misc"

g=$T/gel-stock-default
gmeter "$g"
: > "$g/media_rw/stick/opendm858-stock-default.txt"
snap "$g" before
gel "$g" || fail "the GEL install failed with stock-default"
unchanged "$g" before "GEL with opendm858-stock-default.txt"
p10_holds_the_image "$g"
ok "opendm858-stock-default.txt keeps the stock loader, with no command in misc"

g=$T/gel-stock-default-old-copy
gmeter "$g"
: > "$g/media_rw/stick/opendm858-stock-default.txt"
mkdir -p "$g/data/opendm858"
head -c 204800 /dev/urandom > "$g/data/opendm858/u-boot-sunxi-with-spl.bin"
ours_at "$g/data/opendm858/u-boot-sunxi-with-spl.bin" 0
gel "$g" || fail "the GEL install failed with stock-default and an old copy"
same "$g/data/opendm858/u-boot-sunxi-with-spl.bin" "$g/ours.bin" "GEL with stock-default: the kept copy of our loader"
ok "with the stock loader staying, the kept copy of our loader is still the GEL's (for the boot choice)"

g=$T/gel-no-loader
gmeter "$g"
: > "$g/media_rw/stick/opendm858-no-loader.txt"
gel "$g" || fail "the GEL install failed with no-loader"
same "$g/mmcblk0" "$g/mmcblk0.stock" "GEL with opendm858-no-loader.txt: the user area"
command_is "$g" on "GEL with opendm858-no-loader.txt"
p10_holds_the_image "$g"
ok "opendm858-no-loader.txt keeps the stock loader too, which starts OpenDM858 by the command in misc"

# what a power cut in an update leaves: no loader at sector 16, half an image
g=$T/gel-after-a-cut
gmeter "$g"
dd if=/dev/zero of="$g/mmcblk0" bs=512 seek=16 count=1 conv=notrunc 2>/dev/null
dd if=/dev/urandom of="$g/mmcblk0p10" bs=512 seek=1 count=60 conv=notrunc 2>/dev/null
dd if=/dev/zero of="$g/mmcblk0p10" bs=512 count=1 conv=notrunc 2>/dev/null
gel "$g" || fail "the GEL install failed after a power cut: $(cat "$g/media_rw/stick/opendm858-install.log")"
[ ! -e "$g/media_rw/stick/opendm858-p10-stock-recovery.img" ] || fail "half an image was kept as the stock's recovery slot"
at16 "$g" "$g/ours.bin" "GEL after a power cut"
command_is "$g" off "GEL after a power cut"
p10_holds_the_image "$g"
head4 "$g/mmcblk0.stock" > "$g/expect"
same "$g/data/opendm858/opendm858-stock-loader.img" "$g/expect" "GEL after a power cut: the stock loader kept"
same "$g/media_rw/stick/opendm858-stock-loader.img" "$g/expect" "GEL after a power cut: the stock loader on the stick"
ok "the GEL install repairs what a power cut in an update left"

# the stock's updater unpacks a damaged file without a word: each part of it changed, then cut short, then missing
gmeter "$T/gel-whole"
g=$T/gel-damaged
for part in shell/do_extract.sh tools/opendm858-boot.img tools/u-boot-sunxi-with-spl.bin tools/emmc-install.sh tools/md5sums; do
	for how in changed short missing; do
		rm -rf "$g"
		cp -r "$T/gel-whole" "$g"
		case $how in
		changed) printf '#' >> "$g/tmp/$part" ;;
		short) head -c 100 "$T/gel-whole/tmp/$part" > "$g/tmp/$part" ;;
		missing) rm "$g/tmp/$part" ;;
		esac
		gel_stops "$g" "$part $how" "err:The update file is damaged, nothing installed: copy it to the USB stick again"
		# (without the script itself nothing runs: its first case is enough)
		[ $part != shell/do_extract.sh ] || break
	done
done
ok "a damaged update file is not installed, whichever part of it is damaged"

g=$T/gel-wrong-loader
gmeter "$g"
cp "$g/mmcblk0" "$g/tmp/tools/u-boot-sunxi-with-spl.bin"
(cd "$g/tmp" && md5sum $(cut -c 35- tools/md5sums) > "$g/a" && cp "$g/a" tools/md5sums)
cp "$g/mmcblk0p10" "$g/p10.before"
snap "$g" before
if gel "$g"; then fail "the GEL install took a loader that is not ours"; fi
grep -q "is not the OpenDM858 loader" "$g/media_rw/stick/opendm858-install.log" || fail "a GEL with the wrong loader said nothing"
screen_is "$g" "err:OpenDM858 is not installed: opendm858-install.log next to the update file says why" "a GEL with the wrong loader"
unchanged "$g" before "a GEL with the wrong loader"
same "$g/mmcblk0p10" "$g/p10.before" "the recovery slot after a refused GEL"
ok "a GEL whose loader is not ours writes nothing"

# --- the stock loader in utilities/restore-stock, for a meter with no copy of its own left

m=$T/restore-stock
theirs=$here/../../utilities/restore-stock/dm858-stock-loader.img
meter "$m"
snap "$m" before
installed "$m"
cp "$theirs" "$m/keep/opendm858-stock-loader.img"
cp "$m/mmcblk0p10" "$m/p10.before"
emmc "$m" default stock --yes >/dev/null
cp "$m/mmcblk0.before" "$m/expect"
dd if="$theirs" of="$m/expect" bs=512 skip=16 seek=16 count=8176 conv=notrunc 2>/dev/null
same "$m/mmcblk0" "$m/expect" "default stock with the repository's stock loader: the user area"
p6_and_misc_unchanged "$m" before "default stock with the repository's stock loader"
same "$m/mmcblk0p10" "$m/p10.before" "default stock with the repository's stock loader: the recovery slot"
ok "the stock loader in utilities/restore-stock brings the stock back; partition table and OpenDM858 stay"

echo "all $n boot choice cases pass"
