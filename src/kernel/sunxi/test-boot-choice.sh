#!/bin/sh
# Copyright (C) 2026 OpenDM858
# SPDX-License-Identifier: GPL-2.0-or-later
#
# test-boot-choice.sh: the boot choice and the installs of emmc-install.sh, the GEL install (gel/do_extract.sh) and the
# restore kit (utilities/restore-stock) on files standing in for the DM858's eMMC - no device is touched. Each case
# builds a fake meter in a temporary folder (a 6 MiB "eMMC" with a partition table in sector 0 and the stock loader at
# sector 16, p6 with the stock boot image's magic, a cleared misc, a recovery slot), runs the script on it and compares
# the bytes. CI runs it; anyone can: sh src/kernel/sunxi/test-boot-choice.sh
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
spl_at_16() { [ "$(dd if="$1" bs=1 skip=8212 count=3 2>/dev/null)" = SPL ]; }
magic() { dd if="$1" bs=1 count="${2:-8}" 2>/dev/null; }
head4() { dd if="$1" bs=1048576 count=4 2>/dev/null; }
same() { cmp -s "$1" "$2" || fail "$3: $1 differs from $2"; }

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
# an installed meter: our loader at sector 16, the flags set
installed() {
	dd if="$1/ours.bin" of="$1/mmcblk0" bs=1024 seek=8 conv=notrunc 2>/dev/null
	put "$1/mmcblk0p6" 0 'OPEN858!'
	put "$1/mmcblk0p9" 0 'boot-recovery'
	put "$1/mmcblk0p9" 16384 'boot-recovery'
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

m=$T/show
meter "$m"
installed "$m"
emmc "$m" show > "$m/log"
grep -q 'p6 (stock boot) first bytes:  OPEN858!' "$m/log" && grep -q 'misc command at 0:     boot-recovery' "$m/log" \
	|| fail "show did not print the magics: $(cat "$m/log")"
emmc "$m" loader show | grep -q 'the ours loader (\.\.\.\.eGON\.BT0' || fail "loader show did not print the loader's header"
ok "show and loader show print what they read"

# --- emmc-install.sh install: the image, after the loader beside it

# a release in DIR/rel: an image and a loader of ours that is not the one ours.bin installed
release() {
	mkdir -p "$1/rel"
	image "$1/rel/opendm858-boot.img"
	head -c 102400 /dev/urandom > "$1/rel/u-boot-sunxi-with-spl.bin"
	ours_at "$1/rel/u-boot-sunxi-with-spl.bin" 0
}
# sector 16 on holds FILE (100 KiB, as the loaders here are)
at16() { dd if="$1/mmcblk0" of="$1/a" bs=1024 skip=8 count=100 2>/dev/null; same "$1/a" "$2" "$3"; }
p10_is() { dd if="$1/mmcblk0p10" of="$1/a" bs=65536 count=1 2>/dev/null; same "$1/a" "$2" "$3"; }

m=$T/install-update
meter "$m"
installed "$m"
release "$m"
cp "$m/mmcblk0p10" "$m/mmcblk0p10.before"
emmc "$m" install "$m/rel/opendm858-boot.img" --yes >/dev/null
at16 "$m" "$m/rel/u-boot-sunxi-with-spl.bin" "install: sector 16"
same "$m/keep/u-boot-sunxi-with-spl.bin" "$m/rel/u-boot-sunxi-with-spl.bin" "install: the kept copy of our loader"
[ ! -e "$m/keep/opendm858-loader-before-update.bin" ] || fail "install: the copy of the replaced loader stayed"
p10_is "$m" "$m/rel/opendm858-boot.img" "install: the recovery slot"
[ "$(magic "$m/mmcblk0p6")" = OPEN858! ] && [ "$(magic "$m/mmcblk0p9" 13)" = boot-recovery ] || fail "install: the flags are not back"
same "$m/keep/opendm858-p10-backup.img" "$m/mmcblk0p10.before" "install: the slot kept in the meter"
ok "install puts the loader beside the image in first when ours is at sector 16, then the image; the flags stay"

m=$T/install-named-loader
meter "$m"
installed "$m"
release "$m"
mv "$m/rel/u-boot-sunxi-with-spl.bin" "$m/named.bin"
emmc "$m" install "$m/rel/opendm858-boot.img" "$m/named.bin" --yes >/dev/null
at16 "$m" "$m/named.bin" "install IMAGE LOADER: sector 16"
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
ok "with the stock loader at sector 16, install leaves it and keeps the release's loader for the boot choice"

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
[ ! -e "$m/keep/u-boot-sunxi-with-spl.bin" ] || fail "a refused install kept its loader"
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
[ ! -e "$m/keep/u-boot-sunxi-with-spl.bin" ] || fail "a dry run kept the loader"
ok "install without --yes writes nothing"

# a loader write that does not take: the eMMC refuses writes (a read-only file; root writes anyway)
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
	grep -q "the previous one is back" "$m/log" || fail "install with a failing loader write said: $(cat "$m/log")"
	unchanged "$m" before "a loader write that did not take"
	same "$m/mmcblk0p10" "$m/p10.before" "the recovery slot after a loader write that did not take"
	[ ! -e "$m/keep/opendm858-loader-before-update.bin" ] || fail "the copy of the previous loader stayed though it is back"
	ok "a loader write that does not take stops the install before the image, with the previous loader in place"

	m=$T/install-image-fails
	meter "$m"
	installed "$m"
	release "$m"
	cp "$m/mmcblk0p10" "$m/p10.before"
	snap "$m" before
	chmod a-w "$m/mmcblk0p10"
	if emmc "$m" install "$m/rel/opendm858-boot.img" --yes >"$m/log" 2>&1; then fail "install said done with a recovery slot that did not take the image"; fi
	chmod u+w "$m/mmcblk0p10"
	grep -q "did not take: the slot holds what it held before" "$m/log" || fail "a failed image write said: $(cat "$m/log")"
	same "$m/mmcblk0p10" "$m/p10.before" "the slot after an image that did not take"
	for f in mmcblk0p6 mmcblk0p9; do same "$m/$f" "$m/$f.before" "the flags after an image that did not take"; done
	ok "an image the slot does not take fails the install, with the slot and the flags as they were"
fi

# --- loaders the boot ROM would refuse, and images the loader at sector 16 would not boot

m=$T/install-torn-loader
meter "$m"
installed "$m"
release "$m"
tear "$m/mmcblk0" 8192
[ "$(DM858_DEV="$m/mmcblk0" sh "$here/emmc-install.sh" loader show | grep -c broken)" = 1 ] || fail "loader show: a torn loader is not called broken"
emmc "$m" install "$m/rel/opendm858-boot.img" --yes >/dev/null
at16 "$m" "$m/rel/u-boot-sunxi-with-spl.bin" "install over a torn loader: sector 16"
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

# --- the GEL install (gel/do_extract.sh)

# a fake meter as the stock updater hands it to the GEL: its files unpacked, a stick with the GEL
gmeter() {
	g=$1
	meter "$g"
	mkdir -p "$g/tmp/tools" "$g/media_rw/stick"
	cp "$g/ours.bin" "$g/tmp/tools/u-boot-sunxi-with-spl.bin"
	image "$g/tmp/tools/opendm858-boot.img"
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
ok "without a stick the stock loader is still kept, in the meter"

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

g=$T/gel-stock-default-old-copy
gmeter "$g"
: > "$g/media_rw/stick/opendm858-stock-default.txt"
mkdir -p "$g/data/opendm858"
head -c 102400 /dev/urandom > "$g/data/opendm858/u-boot-sunxi-with-spl.bin"
ours_at "$g/data/opendm858/u-boot-sunxi-with-spl.bin" 0
gel "$g" || fail "the GEL install failed with stock-default and an old copy"
same "$g/data/opendm858/u-boot-sunxi-with-spl.bin" "$g/ours.bin" "GEL with stock-default: the kept copy of our loader"
ok "with the stock loader staying, the kept copy of our loader is still the GEL's (for the boot choice)"

g=$T/gel-wrong-loader
gmeter "$g"
cp "$g/mmcblk0" "$g/tmp/tools/u-boot-sunxi-with-spl.bin"
cp "$g/mmcblk0p10" "$g/p10.before"
snap "$g" before
if gel "$g"; then fail "the GEL install took a loader that is not ours"; fi
unchanged "$g" before "a GEL with the wrong loader"
same "$g/mmcblk0p10" "$g/p10.before" "the recovery slot after a refused GEL"
ok "a GEL whose loader is not ours writes nothing"

# --- the restore kit: restore-stock.sh as a PC runs it, over an ssh that runs the meter's commands on the fake meter

kit=$here/../../../utilities/restore-stock
restore_kit() {
	m=$1
	shift
	mkdir -p "$m/bin" "$m/tmp"
	cat > "$m/bin/ssh" <<'EOF'
#!/bin/sh
for cmd; do :; done
exec sh -c "$(printf '%s' "$cmd" | sed -e 's|\[ -b |[ -f |g' -e "s|/dev/mmcblk0|$METER/mmcblk0|g" \
	-e "s|/tmp/dm858|$METER/tmp/dm858|g")"
EOF
	chmod +x "$m/bin/ssh"
	METER="$m" PATH="$m/bin:$PATH" sh "$kit/restore-stock.sh" root@meter "$@"
}

m=$T/restore-kit
meter "$m"
snap "$m" before
installed "$m"
snap "$m" installed
cp "$m/mmcblk0p10" "$m/p10.before"
restore_kit "$m" > "$m/log" 2>&1 || fail "the restore kit's dry run: $(cat "$m/log")"
unchanged "$m" installed "the restore kit's dry run"
restore_kit "$m" --yes > "$m/log" 2>&1 || fail "the restore kit: $(cat "$m/log")"
dd if="$m/mmcblk0" of="$m/a" bs=512 count=16 2>/dev/null
dd if="$m/mmcblk0.installed" of="$m/b" bs=512 count=16 2>/dev/null
same "$m/a" "$m/b" "the restore kit: sectors 0-15, the partition table"
dd if="$m/mmcblk0" of="$m/a" bs=512 skip=16 count=8176 2>/dev/null
dd if="$kit/dm858-stock-loader.img" of="$m/b" bs=512 skip=16 count=8176 2>/dev/null
same "$m/a" "$m/b" "the restore kit: the stock loader"
dd if="$m/mmcblk0" of="$m/a" bs=512 skip=8192 2>/dev/null
dd if="$m/mmcblk0.installed" of="$m/b" bs=512 skip=8192 2>/dev/null
same "$m/a" "$m/b" "the restore kit: past the loader"
same "$m/mmcblk0p6" "$m/mmcblk0p6.before" "the restore kit: the stock boot image"
same "$m/mmcblk0p9" "$m/mmcblk0p9.before" "the restore kit: misc"
same "$m/mmcblk0p10" "$m/p10.before" "the restore kit: the recovery slot"
ok "the restore kit writes the stock loader from sector 16 on and the flags; the partition table and OpenDM858 stay"

echo "all $n boot choice cases pass"
