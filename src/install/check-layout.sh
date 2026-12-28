#!/bin/sh
# Copyright (C) 2026 OpenDM858
# SPDX-License-Identifier: GPL-2.0-or-later
#
# check-layout.sh: every place that names a boot address agrees with layout.env.
#
#   src/install/check-layout.sh    the sources (CI runs it); after a kernel build also the kernel's end
#
# The DTS's /chosen holds the initramfs address as an empty placeholder (mkbootimg.py writes the
# exact range into the DTB it appends); the falcon SPL and our full U-Boot take the addresses from
# the image header, so neither may name one of its own; the SPL's address check stops where
# layout.env says U-Boot sits, and the installs check an image without its loader with the same
# numbers; fel-boot.sh, mkbootimg.py, draw-layout.py and draw-sectors.py (the pictures in
# docs/dm858-boot.md and docs/dm858-storage.md) read layout.env. After a build, the unpacked kernel
# (System.map's _end) must end below the zImage it unpacks from.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
src=$(cd "$here/.." && pwd)
. "$here/layout.env"
fail() { echo "check-layout: $*" >&2; exit 1; }
hex() { printf '0x%08x' $(($1)); }

dts=$src/kernel/dts/sun8i-r40-rigol-dm858.dts
grep -q "linux,initrd-start = <$(hex "$INITRD_ADDR")>;" "$dts" || fail "$dts: /chosen linux,initrd-start is not $INITRD_ADDR"
grep -q "linux,initrd-end = <$(hex "$INITRD_ADDR")>;" "$dts" || fail "$dts: /chosen linux,initrd-end is not the empty placeholder at $INITRD_ADDR"

spl=$src/uboot/patches/0001-falcon-spl-dm858.patch
for at in 12 20 28; do
	grep -q "hdr + $at, 4" "$spl" || fail "$spl: the falcon SPL does not read the address at header offset $at"
done
if grep -n '^+.*0x4[0-9a-fA-F]\{7\}' "$spl"; then fail "$spl: the falcon SPL names an address of its own (above)"; fi
falcon=$src/uboot/dm858-falcon.h
grep -q "DM858_RAM_HI	$(hex "$UBOOT_ADDR")U" "$falcon" || fail "$falcon: DM858_RAM_HI is not U-Boot's address $UBOOT_ADDR"
# the installs check an image that comes without its loader the way the SPL will: the same numbers
for name in RAM_LO RAM_HI ZIMAGE_HI; do
	v=$(sed -n "s/^#define DM858_$name[[:space:]]*\(0x[0-9a-fA-F]*\)U.*/\1/p" "$falcon")
	[ -n "$v" ] || fail "$falcon: no DM858_$name"
	grep -q "^FALCON_$name=$(hex "$v")$" "$here/emmc-install.sh" || fail "emmc-install.sh: FALCON_$name is not $v ($falcon)"
	rs=$(printf '0x%04x_%04x' $((v >> 16)) $((v & 0xffff)))
	grep -qi "^const $name: u32 = $rs;" "$src/app/meter/src/app/boot.rs" || fail "src/app/meter/src/app/boot.rs: $name is not $v ($falcon)"
done

cfg=$src/uboot/rigol_dm858_defconfig
for v in kernel_addr_r ramdisk_addr_r fdt_addr_r; do
	grep -q "setexpr $v \*\${hdr}" "$cfg" || fail "$cfg: the bootcmd does not take $v from the image header"
done

grep -q 'layout.env' "$src/fel/fel-boot.sh" || fail "fel-boot.sh does not read layout.env"
grep -q 'layout.env' "$here/mkbootimg.py" || fail "mkbootimg.py does not read layout.env"

map=$src/kernel/out/System.map
if [ -f "$map" ]; then
	e=$(awk '$3 == "_end" { print $1 }' "$map")
	[ -n "$e" ] || fail "$map: no _end"
	end=$((0x$e - 0xC0000000 + 0x40000000))
	[ "$end" -le $((KERNEL_ADDR)) ] || fail "the kernel unpacks to $(hex "$end"), past the zImage at $KERNEL_ADDR: give it room in layout.env"
	echo "check-layout: the kernel ends at $(hex "$end"), $(((KERNEL_ADDR - end) / 1024)) KiB below the zImage"
fi
# the pictures in the docs are drawn from layout.env and the installs: they must be the ones drawn now
if command -v python3 >/dev/null 2>&1; then
	python3 "$here/draw-layout.py" --check || fail "the layout picture is stale: run src/install/draw-layout.py"
	python3 "$here/draw-sectors.py" --check || fail "the sector pictures are stale: run src/install/draw-sectors.py"
fi
echo "check-layout: every boot address agrees with layout.env"
