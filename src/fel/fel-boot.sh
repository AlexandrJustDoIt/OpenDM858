#!/bin/sh
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
# fel-boot.sh: boot the DM858 (kernel + opendm858) over the Allwinner FEL USB mode, writing nothing to the eMMC.
#
#   src/fel/fel-boot.sh                       the development boot: zImage, DTB and initramfs from the build
#   IMG=src/install/out/opendm858-boot.img src/fel/fel-boot.sh
#                                             an install image, booted as an installed meter boots it
#
# The device must be in FEL mode first (see below). This is the safe way to test U-Boot and the kernel: nothing is
# written to the device, and a power cycle boots what its eMMC holds.
#
# Enter FEL mode (two ways):
#   1. from the stock Android over the network:  adb shell reboot efex   (from OpenDM858: /sbin/reboot-efex)
#   2. press the FEL/bootloader key during power-on, if the board has one
# In FEL mode the USB shows as 1f3a:efe8 (Allwinner FEL).
#
# The files it loads (build them first):
#   src/uboot/out/u-boot-sunxi-with-spl.bin
#   src/kernel/out/zImage                     (the plain zImage: no DTB appended)
#   src/kernel/out/sun8i-r40-rigol-dm858.dtb
#   src/initramfs/out/initramfs.cpio.zst      (the archive the install image carries)
# Paths can be overridden for a diagnostic build without touching the working artifacts:
#   ZIMAGE=/path/zImage DTB=/path/board.dtb INITRAMFS=/path/debug.cpio.zst src/fel/fel-boot.sh
#
# Everything goes where an installed meter has it: U-Boot's standard sunxi addresses in src/install/layout.env.
# U-Boot's own bootcmd boots the eMMC (see src/uboot/rigol_dm858_defconfig), so a uEnv tells it what to boot instead;
# sunxi-fel hands its address to U-Boot, which imports it only when started over FEL. The uEnv also stops U-Boot from
# copying the initramfs and the DTB to the top of its area (initrd_high, fdt_high), so the kernel unpacks the
# archive where it was loaded, growing up from INITRD_ADDR as on an installed meter.
# - The development boot passes the archive's exact range in U-Boot's bootz, which writes it into the DTB.
# - IMG= loads each part of the install image to the address its header names and passes no range at all: the
#   kernel takes it from the DTB appended to the zImage, as on an installed meter. Not part of the test: the loader's
#   reading of the recovery slot, and the kernel's start straight from the SPL (U-Boot runs here).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
src=$(cd "$here/.." && pwd)
kernel="$src/kernel/out"
. "$src/install/layout.env"
uboot="${UBOOT:-$src/uboot/out/u-boot-sunxi-with-spl.bin}"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

if [ -n "${IMG:-}" ]; then
	[ -f "$IMG" ] || { echo "missing $IMG" >&2; exit 1; }
	[ "$(dd if="$IMG" bs=8 count=1 2>/dev/null)" = "ANDROID!" ] || { echo "$IMG is not a boot image" >&2; exit 1; }
	# the header: kernel size, address; ramdisk size, address; second (the DTB) size, address; tags; page
	set -- $(od -An -tu4 -j8 -N32 "$IMG")
	ksize=$1 kaddr=$2 rsize=$3 raddr=$4 dsize=$5 daddr=$6 page=$8
	seg() { # NAME OFFSET SIZE: a part of the image
		dd if="$IMG" of="$work/$1" iflag=skip_bytes,count_bytes skip="$2" count="$3" 2>/dev/null
	}
	pg() { echo $(( ($1 + page - 1) / page * page )); }
	seg zimage "$page" "$ksize"
	seg initramfs $((page + $(pg "$ksize"))) "$rsize"
	seg dtb $((page + $(pg "$ksize") + $(pg "$rsize"))) "$dsize"
	zimage=$work/zimage dtb=$work/dtb initramfs=$work/initramfs
	KERNEL_ADDR=$(printf '0x%x' "$kaddr") INITRD_ADDR=$(printf '0x%x' "$raddr") DTB_ADDR=$(printf '0x%x' "$daddr")
else
	zimage="${ZIMAGE:-$kernel/zImage}"
	dtb="${DTB:-$kernel/sun8i-r40-rigol-dm858.dtb}"
	initramfs="${INITRAMFS:-$src/initramfs/out/initramfs.cpio.zst}"
fi

for f in "$uboot" "$zimage" "$dtb" "$initramfs"; do
	[ -f "$f" ] || { echo "missing $f (run the build scripts)" >&2; exit 1; }
done

# A DTB appended to the zImage wins over the one U-Boot passes, so the development boot needs the plain zImage:
# the zImage's own header (end address at 0x2c) says where it ends.
zend=$(od -An -tu4 -j44 -N4 "$zimage" | tr -d ' ')
if [ -z "${IMG:-}" ] && [ "$(stat -c %s "$zimage")" -gt "$zend" ]; then
	echo "$zimage has something appended (a DTB?): the development boot needs the plain zImage (src/kernel/out/zImage)," >&2
	echo "       and IMG= boots an install image with its DTB" >&2
	exit 1
fi

# The initramfs packs the kernel's modules (modules.tar.gz), so a stale one boots the previous
# display driver without any error. Refuse the default initramfs when it predates the built
# modules. An explicit INITRAMFS= override is the caller's choice and is not checked.
if [ -z "${INITRAMFS:-}" ] && [ -z "${IMG:-}" ]; then
	mod="$kernel/modules.tar.gz"
	if [ -f "$mod" ] && [ "$initramfs" -ot "$mod" ]; then
		echo "error: $initramfs is older than $mod" >&2
		echo "       the FEL boot would load the previous modules; run src/initramfs/build.sh" >&2
		exit 1
	fi
fi

# sunxi-fel: built once and kept in out/ (in a container with libusb + libfdt).
# The image is opendm858_kbuild_image plus the tool's build deps, tagged by the hash of its Dockerfile
# (src/docker.sh), so a new base or a new line rebuilds it.
. "$src/docker.sh"
fel_dir="$here/out/sunxi-fel"
if [ ! -x "$fel_dir/sunxi-fel" ]; then
	fel_image=$(opendm858_fel_image) || exit 1
	echo "building sunxi-fel ..." >&2
	mkdir -p "$fel_dir"
	docker run --rm -e OUT_OWNER="$(id -u):$(id -g)" -v "$fel_dir:/out" "$fel_image" sh -c '
		git clone --depth 1 https://github.com/linux-sunxi/sunxi-tools.git /tmp/st >/dev/null 2>&1
		cd /tmp/st && make sunxi-fel >/dev/null 2>&1
		cp sunxi-fel /out/
		for l in $(ldd sunxi-fel | grep -oE "/[^ ]+\.so[^ ]*" | sort -u); do cp "$l" /out/ 2>/dev/null || true; done
		chown -R "$OUT_OWNER" /out
	'
fi

# Each part must end below the next one: the zImage below the DTB, the DTB below the uEnv, the initramfs below U-Boot.
zsize=$(stat -c %s "$zimage") dsize=$(stat -c %s "$dtb") initrd_size=$(stat -c %s "$initramfs")
[ $((KERNEL_ADDR + zsize)) -le $((DTB_ADDR)) ] || { echo "$zimage does not fit below the DTB at $DTB_ADDR" >&2; exit 1; }
[ $((DTB_ADDR + dsize)) -le $((UENV_ADDR)) ] || { echo "$dtb does not fit below the uEnv at $UENV_ADDR" >&2; exit 1; }
[ $((INITRD_ADDR + initrd_size)) -le $((UBOOT_ADDR)) ] || { echo "$initramfs does not fit below U-Boot at $UBOOT_ADDR" >&2; exit 1; }
[ $((INITRD_ADDR)) -ge $((UENV_ADDR + 4096)) ] || [ $((INITRD_ADDR + initrd_size)) -le $((UENV_ADDR)) ] \
	|| { echo "$initramfs at $INITRD_ADDR overlaps the uEnv at $UENV_ADDR" >&2; exit 1; }

# The uEnv: sunxi-fel knows one by its "#=uEnv" first line.
# bootm_boot_mode sec is set as the eMMC bootcmd sets it (the decompressor crashes in non-secure mode).
uenv=$work/uenv
if [ -n "${IMG:-}" ]; then
	initrd_arg=-
	how="no initramfs range: the kernel reads it from the DTB appended to the zImage, as installed"
else
	initrd_arg=$(printf '%s:0x%x' "$INITRD_ADDR" "$initrd_size")
	how="exact range $initrd_arg, in place"
fi
printf '#=uEnv\nbootcmd=setenv bootm_boot_mode sec; setenv initrd_high 0xffffffff; setenv fdt_high 0xffffffff; bootz %s %s %s\n' \
	"$KERNEL_ADDR" "$initrd_arg" "$DTB_ADDR" >"$uenv"
echo "FEL boot: SPL+U-Boot, zImage $KERNEL_ADDR, DTB $DTB_ADDR, initramfs $INITRD_ADDR ($initrd_size bytes; $how), uEnv $UENV_ADDR" >&2

# The whole transfer runs as one fel session (a separate invocation would leave the FEL connection stale).
LD_LIBRARY_PATH="$fel_dir" "$fel_dir/sunxi-fel" \
	spl "$uboot" \
	write "$KERNEL_ADDR" "$zimage" \
	write "$DTB_ADDR" "$dtb" \
	write "$INITRD_ADDR" "$initramfs" \
	write "$UENV_ADDR" "$uenv" \
	exe "$UBOOT_ADDR" 2>&1
echo "U-Boot launched; the kernel and opendm858 --live now boot (console on the panel if the display/backlight work, and on UART0)."
