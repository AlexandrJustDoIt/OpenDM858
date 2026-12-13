#!/bin/sh
# SPDX-License-Identifier: GPL-2.0-or-later
# build-firmware.sh - the OpenDM858 firmware for the recovery slot, built in WSL (or any Linux
# with the packages of kernel/sunxi/setup-wsl.sh). The local build-firmware.bat runs it after building the
# meter app; on Linux build the app first:
#   (cd meter && cargo build --release --target armv7-unknown-linux-musleabihf)
#
#   tools/dm858/build-firmware.sh            the kernel only when it is not built yet
#   tools/dm858/build-firmware.sh --kernel   rebuild the kernel too (about 5-15 minutes)
#
# Results in firmware/ at the top of the repository:
#   opendm858-update.img   the boot image for the recovery slot p10: dm858-install installs it,
#                          and OpenDM858's own System > Install Update takes the same file
#   emmc-install.sh        the on-device installer dm858-install uses
#   VERSION.txt            what was built, when, and the checksums
set -eu
repo=$(cd "$(dirname "$0")/../.." && pwd)
S="$repo/kernel/sunxi"
fw="$repo/firmware"
meter="$repo/meter/target/armv7-unknown-linux-musleabihf/release/opendm858"
img="$fw/opendm858-update.img"

say() { echo "build-firmware: $*"; }
die() { echo "build-firmware: $*" >&2; exit 1; }

[ -f "$meter" ] || die "no $meter - build the meter app for ARM first (cargo build --release --target armv7-unknown-linux-musleabihf in meter/)"
command -v arm-linux-gnueabihf-gcc >/dev/null 2>&1 || die "no ARM cross compiler - run kernel/sunxi/setup-wsl.sh as root"

# the kernel: built natively (no Docker) into a work tree on the Linux file system
if [ "${1:-}" = --kernel ] || [ ! -f "$S/out/base/zImage" ] || [ ! -f "$S/out/base/System.map" ]; then
	say "building the kernel (Linux 6.12 for the R40) - this takes a while the first time"
	sh "$S/build.sh" --native
else
	say "kernel: reusing $S/out/base (rebuild with --kernel)"
	sh "$S/initramfs.sh"
fi

# the ramdisk the boot image carries (initramfs.sh writes it), and the image: mkbootimg.py appends the DTB to the
# zImage itself and checks the layout against the kernel's System.map (docs/dm858-boot.md)
ramdisk="$S/initramfs.cpio.zst"
[ -f "$ramdisk" ] || die "no $ramdisk - initramfs.sh did not run"

mkdir -p "$fw"
python3 "$S/mkbootimg.py" "$S/out/base/zImage" "$ramdisk" "$S/out/base/sun8i-r40-rigol-dm858.dtb" "$img" \
	--system-map "$S/out/base/System.map"
[ "$(head -c 8 "$img")" = "ANDROID!" ] || die "$img is not an Android boot image"
size=$(wc -c < "$img")
# the recovery slot p10 is 32 MiB on the stock table
[ "$size" -le 33554432 ] || die "$img is $size bytes - larger than the 32 MiB recovery slot"
cp "$S/emmc-install.sh" "$fw/emmc-install.sh"

{
	echo "OpenDM858 firmware for the Rigol DM858 - the recovery slot (p10) image"
	echo "built:   $(date -u '+%Y-%m-%d %H:%M:%S UTC')"
	echo "source:  $(cd "$repo" && git describe --always --dirty 2>/dev/null || echo unknown) ($(cd "$repo" && git rev-parse --abbrev-ref HEAD 2>/dev/null || echo -))"
	echo "kernel:  $(cat "$S/out/base/kernel.release" 2>/dev/null || echo ?)"
	echo "ramdisk: $(basename "$ramdisk")"
	echo "size:    $size bytes"
	echo
	(cd "$fw" && sha256sum opendm858-update.img emmc-install.sh)
	echo
	echo "Install:  dm858.ps1 install (after dm858.ps1 backup), from the meter's stock system over adb."
	echo "Update:   the same, or copy opendm858-update.img to a USB stick and use"
	echo "          Menu > System > Install Update in OpenDM858."
} > "$fw/VERSION.txt"
say "done:"
cat "$fw/VERSION.txt"
