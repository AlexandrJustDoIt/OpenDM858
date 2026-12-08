#!/bin/sh
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
# fel-boot.sh: boot the DM858 (kernel + opendm858) over the Allwinner FEL USB mode, without writing anything to the eMMC.
#
#   kernel/sunxi/fel-boot.sh            build sunxi-fel if needed, then load SPL + kernel + DTB + initramfs and run U-Boot
#
# The device must be in FEL mode first (see below). This is the safe way to test U-Boot and the kernel: a power-cycle
# returns the stock Android. Nothing is written to the device.
#
# Enter FEL mode (two ways):
#   1. from the stock Android over the network:  adb shell reboot efex
#   2. press the FEL/bootloader key during power-on, if the board has one
# In FEL mode the USB shows as 1f3a:efe8 (Allwinner FEL).
#
# The files it loads (build them first):
#   kernel/sunxi/uboot/out/u-boot-sunxi-with-spl.bin
#   kernel/sunxi/out/base/Image                         (the zImage)
#   kernel/sunxi/out/base/sun8i-r40-rigol-dm858.dtb
#   kernel/sunxi/initramfs.cpio.gz                      (opendm858 as /init; built by kernel/sunxi/initramfs.sh)
set -eu
here=$(cd "$(dirname "$0")" && pwd)
out="$here/out/base"
# Paths can be overridden for a diagnostic build without touching the working artifacts:
#   ZIMAGE=/path/zImage DTB=/path/board.dtb INITRAMFS=/path/debug.cpio.gz kernel/sunxi/fel-boot.sh
uboot="${UBOOT:-$here/uboot/out/u-boot-sunxi-with-spl.bin}"
zimage="${ZIMAGE:-$out/Image}"
dtb="${DTB:-$out/sun8i-r40-rigol-dm858.dtb}"
initramfs="${INITRAMFS:-$here/initramfs.cpio.gz}"

# Addresses (standard sunxi): U-Boot at 0x4a000000, kernel 0x42000000, DTB 0x43000000, initrd 0x41000000, uEnv 0x43100000.
# U-Boot's own bootcmd boots the eMMC (the recovery slot p10, else the stock p6; see uboot/rigol_dm858_defconfig).
# So the script also loads a uEnv whose bootcmd boots the three images above instead.
# sunxi-fel hands its address to U-Boot, which imports it only when it was started over FEL.
# Without it the loaded kernel is ignored: a unit without OpenDM858 in p10 boots the stock kernel and hangs, black.
# (The DTB /chosen window (0x41000000) is the stock-loader slot convention; bootz overrides it here.)
UBOOT_ADDR=0x4a000000
KERNEL_ADDR=0x42000000
DTB_ADDR=0x43000000
INITRD_ADDR=0x41000000
UENV_ADDR=0x43100000

for f in "$uboot" "$zimage" "$dtb" "$initramfs"; do
	[ -f "$f" ] || { echo "missing $f (run the build scripts)" >&2; exit 1; }
done

# The initramfs packs disp.ko, so a stale one boots the previous driver without
# any error.  Refuse the default initramfs when it predates the built module.
# An explicit INITRAMFS= override is the caller's choice and is not checked.
if [ -z "${INITRAMFS:-}" ]; then
	mod="$out/modules/disp.ko"
	if [ -f "$mod" ] && [ "$initramfs" -ot "$mod" ]; then
		echo "error: $initramfs is older than $mod" >&2
		echo "       the FEL boot would load the previous disp.ko; run kernel/sunxi/initramfs.sh (or build-fast.sh)" >&2
		exit 1
	fi
fi

# sunxi-fel: built once, kept next to this script's work dir (in a container with libusb + libfdt).
# The image is opendm858_kbuild_image plus the tool's build deps, tagged by the hash of its Dockerfile
# (docker.sh), so a new base or a new line rebuilds it.
. "$here/docker.sh"
fel_dir="$here/.fel-tool"
fel_image=$(opendm858_fel_image) || exit 1
if [ ! -x "$fel_dir/sunxi-fel" ]; then
	echo "building sunxi-fel ..." >&2
	mkdir -p "$fel_dir"
	docker run --rm -v "$fel_dir:/out" "$fel_image" sh -c '
		git clone --depth 1 https://github.com/linux-sunxi/sunxi-tools.git /tmp/st >/dev/null 2>&1
		cd /tmp/st && make sunxi-fel >/dev/null 2>&1
		cp sunxi-fel /out/
		for l in $(ldd sunxi-fel | grep -oE "/[^ ]+\.so[^ ]*" | sort -u); do cp "$l" /out/ 2>/dev/null || true; done
	'
fi

initrd_size=$(stat -c %s "$initramfs")
# Each image must end below the next one: the initrd below the kernel, the DTB below the uEnv.
[ "$initrd_size" -lt $((KERNEL_ADDR - INITRD_ADDR)) ] || { echo "$initramfs does not fit below $KERNEL_ADDR" >&2; exit 1; }
[ "$(stat -c %s "$dtb")" -lt $((UENV_ADDR - DTB_ADDR)) ] || { echo "$dtb does not fit below $UENV_ADDR" >&2; exit 1; }

# The uEnv: sunxi-fel knows one by its "#=uEnv" first line.
# bootm_boot_mode sec is set as the eMMC bootcmd sets it (the decompressor crashes in non-secure mode).
uenv=$(mktemp)
trap 'rm -f "$uenv"' EXIT
printf '#=uEnv\nbootcmd=setenv bootm_boot_mode sec; bootz %s %s:0x%x %s\n' \
	"$KERNEL_ADDR" "$INITRD_ADDR" "$initrd_size" "$DTB_ADDR" >"$uenv"
echo "FEL boot: SPL+U-Boot, kernel $KERNEL_ADDR, DTB $DTB_ADDR, initrd $INITRD_ADDR ($initrd_size bytes), uEnv $UENV_ADDR" >&2

# The whole transfer runs as one fel session (a separate invocation would leave the FEL connection stale).
LD_LIBRARY_PATH="$fel_dir" "$fel_dir/sunxi-fel" \
	spl "$uboot" \
	write "$KERNEL_ADDR" "$zimage" \
	write "$DTB_ADDR" "$dtb" \
	write "$INITRD_ADDR" "$initramfs" \
	write "$UENV_ADDR" "$uenv" \
	exe "$UBOOT_ADDR" 2>&1
echo "U-Boot launched; the kernel and opendm858 --live now boot (console on the panel if the display/backlight work, and on UART0)."
